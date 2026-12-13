pub mod api;

// Why: build.rs scans this directory so a new namespace is one new file, not an edit to a shared
// registry — otherwise parallel migrations would conflict on every merge.
include!(concat!(env!("OUT_DIR"), "/domain_routes.rs"));
