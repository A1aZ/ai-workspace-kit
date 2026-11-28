fn main() {
    println!("cargo:rerun-if-changed=dashboard.rc");
    println!("cargo:rerun-if-changed=assets/cindy-dashboard.ico");
    embed_resource::compile_for("dashboard.rc", ["cindy-dashboard"], embed_resource::NONE)
        .manifest_required()
        .expect("failed to embed the Dashboard icon");
}
