//! Bygger om craten när en migration läggs till. Utan det upptäcker cargo bara ändringar i befintliga filer.

fn main() {
    println!("cargo::rerun-if-changed=migrations");
    println!("cargo::rerun-if-changed=org_migrations");
}
