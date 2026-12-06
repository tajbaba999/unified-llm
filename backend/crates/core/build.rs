// Rebuild when a migration is added, so `sqlx::migrate!()` embeds it.
// The path is relative to this crate; migrations live at the workspace root.
fn main() {
    println!("cargo:rerun-if-changed=../../migrations");
}
