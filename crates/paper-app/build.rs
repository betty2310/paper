fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    // Put the app icon into the Windows exe. Windows builds run on Windows,
    // so the host's cfg is the target's.
    #[cfg(windows)]
    {
        let rc = "../../packaging/windows/paper.rc";
        let icons = "../../packaging/icons";
        println!("cargo:rerun-if-changed={rc}");
        println!("cargo:rerun-if-changed={icons}/paper.ico");
        embed_resource::compile(rc, embed_resource::ParamsIncludeDirs([icons]))
            .manifest_optional()
            .expect("The resource compiler could not embed the app icon");
    }
}
