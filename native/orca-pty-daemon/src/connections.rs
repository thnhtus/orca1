//! Connection lifecycle: hello + token auth, control/stream pairing, and request dispatch,
//! ported from `src/main/daemon/server/daemon-client-connections.ts` and
//! `daemon-control-request.ts`.
//!
//! Rejections write a hello error and close, exactly like the Electron daemon. Accepted sockets
//! stop reading hello after the first record and switch to control-request parsing. Each socket is
//! read through one persistent `BufReader`: a fresh reader per line would swallow pipelined
//! requests into its discarded buffer.

use crate::ndjson::encode;
use crate::protocol::{hello_error, hello_ok, DaemonEndpointIdentity, HelloMessage, RpcRequest};
use crate::session::{RouteOutcome, Router, SessionRegistry};
#[cfg(unix)]
use crate::session_host::{EventSink, SessionHost};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// One bidirectional daemon socket. `try_clone_handle` shares the same socket so a writer can
/// live in the connection registry while the accepting thread blocks reading.
pub trait Transport: Send {
    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()>;
    fn flush(&mut self) -> std::io::Result<()>;
    fn shutdown(&mut self);
    fn try_clone_handle(&self) -> std::io::Result<Box<dyn Transport>>;
}

#[cfg(unix)]
impl Transport for UnixStream {
    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        Write::write_all(self, bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Write::flush(self)
    }
    fn shutdown(&mut self) {
        let _ = UnixStream::shutdown(self, std::net::Shutdown::Both);
    }
    fn try_clone_handle(&self) -> std::io::Result<Box<dyn Transport>> {
        Ok(Box::new(self.try_clone()?))
    }
}

impl Transport for TcpStream {
    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        Write::write_all(self, bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Write::flush(self)
    }
    fn shutdown(&mut self) {
        let _ = TcpStream::shutdown(self, std::net::Shutdown::Both);
    }
    fn try_clone_handle(&self) -> std::io::Result<Box<dyn Transport>> {
        Ok(Box::new(self.try_clone()?))
    }
}

type SharedTransport = Arc<Mutex<Box<dyn Transport>>>;

#[derive(Default)]
struct ConnectedClient {
    control: Option<SharedTransport>,
    stream: Option<SharedTransport>,
}

#[derive(Default)]
pub struct Connections {
    clients: Mutex<BTreeMap<String, ConnectedClient>>,
}

impl Connections {
    #[allow(dead_code)]
    pub fn stream_count(&self) -> usize {
        self.clients
            .lock()
            .expect("connections")
            .values()
            .filter(|client| client.stream.is_some())
            .count()
    }

    #[allow(dead_code)]
    pub fn client_count(&self) -> usize {
        self.clients.lock().expect("connections").len()
    }

    fn install(
        &self,
        client_id: &str,
        role: &str,
        transport: SharedTransport,
    ) -> Option<SharedTransport> {
        let mut clients = self.clients.lock().expect("connections");
        let client = clients.entry(client_id.to_string()).or_default();
        let slot = if role == "control" {
            &mut client.control
        } else {
            &mut client.stream
        };
        slot.replace(transport)
    }

    #[cfg(unix)]
    fn stream_writer(&self, client_id: &str) -> Option<SharedTransport> {
        let clients = self.clients.lock().expect("connections");
        clients.get(client_id)?.stream.clone()
    }

    fn remove_control(&self, client_id: &str) {
        let mut clients = self.clients.lock().expect("connections");
        if let Some(client) = clients.get_mut(client_id) {
            client.control = None;
            if client.stream.is_none() {
                clients.remove(client_id);
            }
        }
    }

    /// Stops every paired transport; used by daemon shutdown.
    pub fn dispose(&self) {
        let mut clients = self.clients.lock().expect("connections");
        for client in clients.values_mut() {
            for slot in [client.control.as_mut(), client.stream.as_mut()]
                .into_iter()
                .flatten()
            {
                if let Ok(mut transport) = slot.lock() {
                    transport.shutdown();
                }
            }
        }
        clients.clear();
    }
}

pub struct ConnectionContext {
    pub token: String,
    pub protocol_version: u32,
    pub identity: DaemonEndpointIdentity,
    pub connections: Arc<Connections>,
    pub registry: Arc<SessionRegistry>,
    #[cfg(unix)]
    pub host: Arc<SessionHost>,
    pub shutdown_requested: Arc<AtomicBool>,
    pub shutdown_kill_sessions: Arc<AtomicBool>,
}

fn write_transport(transport: &mut (dyn Transport + 'static), value: &Value) -> bool {
    transport.write_all(encode(value).as_bytes()).is_ok() && transport.flush().is_ok()
}

fn write_to(handle: &SharedTransport, value: &Value) {
    if let Ok(mut transport) = handle.lock() {
        write_transport(transport.as_mut(), value);
    }
}

/// Accepts one transport: reads hello, pairs control/stream sockets by client id, then serves
/// control requests until the peer closes.
pub fn serve_connection<T: Transport + Read + 'static>(ctx: &ConnectionContext, transport: T) {
    let writer = match transport.try_clone_handle() {
        Ok(writer) => Arc::new(Mutex::new(writer)),
        Err(_) => return,
    };
    let mut reader = BufReader::new(transport);

    let mut line = String::new();
    let read = match reader.read_line(&mut line) {
        Ok(read) => read,
        Err(_) => {
            if let Ok(mut transport) = writer.lock() {
                transport.shutdown();
            }
            return;
        }
    };
    if read == 0 {
        if let Ok(mut transport) = writer.lock() {
            transport.shutdown();
        }
        return;
    }
    let parsed = serde_json::from_str::<HelloMessage>(line.trim());
    let hello: HelloMessage = match parsed {
        Ok(hello) if hello.kind == "hello" => hello,
        _ => {
            write_to(&writer, &hello_error("Expected hello"));
            if let Ok(mut transport) = writer.lock() {
                transport.shutdown();
            }
            return;
        }
    };
    let reject = |reason: &str| {
        write_to(&writer, &hello_error(reason));
        if let Ok(mut transport) = writer.lock() {
            transport.shutdown();
        }
    };
    if hello.version != ctx.protocol_version {
        reject("Protocol version mismatch");
        return;
    }
    if hello.token != ctx.token {
        reject("Invalid token");
        return;
    }
    if hello.role != "control" && hello.role != "stream" {
        reject("Invalid role");
        return;
    }

    if let Some(previous) =
        ctx.connections
            .install(&hello.client_id, &hello.role, Arc::clone(&writer))
    {
        // A replacement pair owns the client id; shut the old transport down.
        if let Ok(mut previous) = previous.lock() {
            previous.shutdown();
        }
    }
    write_to(&writer, &hello_ok(&ctx.identity));

    if hello.role != "control" {
        // The stream socket stays open for the session host to write events to.
        return;
    }

    loop {
        let mut request_line = String::new();
        match reader.read_line(&mut request_line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        let Ok(request) = serde_json::from_str::<RpcRequest>(request_line.trim()) else {
            continue;
        };
        #[cfg(unix)]
        let stream_sink = ctx
            .connections
            .stream_writer(&hello.client_id)
            .map(|stream| {
                let sink: EventSink = Arc::new(Mutex::new(Box::new(move |event: &Value| {
                    write_to(&stream, event);
                })));
                sink
            });
        #[cfg(unix)]
        let host_result =
            ctx.host
                .handle_request(&request.kind, request.payload.as_ref(), stream_sink);
        #[cfg(not(unix))]
        let host_result: Option<Result<Value, String>> = None;
        let outcome = match host_result {
            Some(result) => match result {
                Ok(payload) => {
                    RouteOutcome::Reply(crate::protocol::ok_response(&request.id, payload))
                }
                Err(error) => {
                    RouteOutcome::Reply(crate::protocol::error_response(&request.id, &error))
                }
            },
            None => {
                let router = Router {
                    registry: &ctx.registry,
                };
                router.route(&request.id, &request.kind, request.payload.as_ref())
            }
        };
        match outcome {
            RouteOutcome::Silent => {}
            RouteOutcome::Reply(reply) => write_to(&writer, &reply),
            RouteOutcome::Shutdown { kill_sessions } => {
                ctx.shutdown_kill_sessions
                    .store(kill_sessions, Ordering::SeqCst);
                // The reply is written before the daemon stops, like deferRpcShutdownUntilReply.
                write_to(
                    &writer,
                    &crate::protocol::ok_response(&request.id, Value::Object(Default::default())),
                );
                ctx.shutdown_requested.store(true, Ordering::SeqCst);
            }
        }
    }
    ctx.connections.remove_control(&hello.client_id);
}
