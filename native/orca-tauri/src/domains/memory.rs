use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::{json, Value};

fn read_process_rss_bytes() -> u64 {
    #[cfg(unix)]
    {
        let pid = std::process::id().to_string();
        let Ok(output) = std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &pid])
            .output()
        else {
            return 0;
        };
        if !output.status.success() {
            return 0;
        }
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse::<u64>()
            .unwrap_or(0)
            .saturating_mul(1024)
    }
    #[cfg(target_os = "windows")]
    {
        let script = format!("(Get-Process -Id {}).WorkingSet64", std::process::id());
        let Ok(output) = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output()
        else {
            return 0;
        };
        if !output.status.success() {
            return 0;
        }
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse::<u64>()
            .unwrap_or(0)
    }
}

fn read_host_memory() -> (u64, u64, u64, &'static str) {
    #[cfg(target_os = "macos")]
    {
        let total = std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .trim()
                    .parse::<u64>()
                    .ok()
            })
            .unwrap_or(0);
        let mut free_pages = 0u64;
        let mut inactive_pages = 0u64;
        let mut page_size = 4096u64;
        if let Ok(vm) = std::process::Command::new("/usr/bin/vm_stat").output() {
            if vm.status.success() {
                let text = String::from_utf8_lossy(&vm.stdout);
                for line in text.lines() {
                    if let Some(rest) = line.split("page size of ").nth(1) {
                        if let Some(num) = rest.split(" bytes").next() {
                            if let Ok(parsed) = num.trim().parse::<u64>() {
                                page_size = parsed;
                            }
                        }
                    } else if let Some(val) = line.strip_prefix("Pages free:") {
                        free_pages = val.trim().trim_end_matches('.').parse::<u64>().unwrap_or(0);
                    } else if let Some(val) = line.strip_prefix("Pages inactive:") {
                        inactive_pages =
                            val.trim().trim_end_matches('.').parse::<u64>().unwrap_or(0);
                    }
                }
            }
        }
        let free = free_pages.saturating_mul(page_size).min(total);
        let available = free_pages
            .saturating_add(inactive_pages)
            .saturating_mul(page_size)
            .min(total);
        (total, free, available.max(free), "memory-pressure")
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") else {
            return (0, 0, 0, "proc-meminfo");
        };
        let mut total = 0u64;
        let mut free = 0u64;
        let mut available = 0u64;
        for line in meminfo.lines() {
            let mut parts = line.split_whitespace();
            let key = parts.next().unwrap_or("");
            let kb = parts
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            match key {
                "MemTotal:" => total = kb.saturating_mul(1024),
                "MemFree:" => free = kb.saturating_mul(1024),
                "MemAvailable:" => available = kb.saturating_mul(1024),
                _ => {}
            }
        }
        (total, free.min(total), available.max(free).min(total), "proc-meminfo")
    }

    #[cfg(target_os = "windows")]
    {
        let script = "$os = Get-CimInstance Win32_OperatingSystem; Write-Output \"$($os.TotalVisibleMemorySize) $($os.FreePhysicalMemory)\"";
        if let Ok(output) = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .output()
        {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout);
                let mut nums = text
                    .split_whitespace()
                    .filter_map(|v| v.parse::<u64>().ok());
                let total = nums.next().unwrap_or(0).saturating_mul(1024);
                let free = nums.next().unwrap_or(0).saturating_mul(1024).min(total);
                return (total, free, free, "free-memory");
            }
        }
        (0, 0, 0, "free-memory")
    }
}

fn memory_get_snapshot(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let rss = read_process_rss_bytes();
    let (total_mem, free_mem, available_mem, source) = read_host_memory();
    let used_mem = total_mem.saturating_sub(available_mem);
    let usage_pct = if total_mem > 0 {
        ((used_mem as f64 / total_mem as f64) * 1000.0).round() / 10.0
    } else {
        0.0
    };
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);

    Ok(json!({
        "app": {
            "cpu": 0,
            "memory": rss,
            "main": { "cpu": 0, "memory": rss },
            "renderer": { "cpu": 0, "memory": 0 },
            "other": { "cpu": 0, "memory": 0 },
            "history": [rss],
        },
        "worktrees": [],
        "host": {
            "totalMemory": total_mem,
            "freeMemory": free_mem,
            "availableMemory": available_mem,
            "availableMemorySource": source,
            "usedMemory": used_mem,
            "memoryUsagePercent": usage_pct,
            "cpuCoreCount": cores,
            "loadAverage1m": 0,
        },
        "processMemoryMetric": "rss",
        "totalCpu": 0,
        "totalMemory": rss,
        "collectedAt": storage::now_millis(),
    }))
}

fn memory_read_perf_notice_signals(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(Value::Null)
}

fn memory_count_hidden_browser_pages(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(Value::from(0))
}

fn memory_resource_window_visible(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Bool(ctx.window.is_visible().unwrap_or(false)))
}

pub const ROUTES: Routes = &[
    ("memory.getSnapshot", memory_get_snapshot),
    ("memory.readPerfNoticeSignals", memory_read_perf_notice_signals),
    (
        "memory.countHiddenBrowserPages",
        memory_count_hidden_browser_pages,
    ),
    (
        "memory.resourceWindowVisible",
        memory_resource_window_visible,
    ),
];
