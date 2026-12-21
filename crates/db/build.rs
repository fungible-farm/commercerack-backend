// Re-embed migrations (sqlx::migrate!) when a file under migrations/ changes.
fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
