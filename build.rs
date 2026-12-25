fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=packaging/windows/zpurge.ico");
        println!("cargo:rerun-if-changed=packaging/windows/zpurge.rc");
        embed_resource::compile(
            "packaging/windows/zpurge.rc",
            embed_resource::ParamsIncludeDirs(["packaging/windows"]),
        )
        .manifest_required()?;
    }
    Ok(())
}
