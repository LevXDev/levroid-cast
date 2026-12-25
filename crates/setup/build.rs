fn main() {
    println!("cargo:rerun-if-changed=../../assets/levroid.ico");
    println!("cargo:rerun-if-changed=../../assets/logo.png");
    println!("cargo:rerun-if-changed=../../dist/LevroidCast.exe");
    let mut res = winresource::WindowsResource::new();
    res.set_icon("../../assets/levroid.ico");
    let app = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../dist/LevroidCast.exe");
    if app.exists() {
        res.append_rc_content(&format!("1 RCDATA \"{}\"", app.display().to_string().replace('\\', "/")));
    }
    res.set("ProductName", "Levroid Cast");
    res.set("FileDescription", "Levroid Cast Setup");
    res.set("CompanyName", "Levser");
    res.set("LegalCopyright", "Apache-2.0");
    res.set("OriginalFilename", "LevroidCastSetup.exe");
    res.set_manifest(
        r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
<requestedExecutionLevel level="asInvoker" uiAccess="false"/>
</requestedPrivileges></security></trustInfo>
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
<supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
</application></compatibility></assembly>"#,
    );
    res.compile().expect("failed to compile LevroidCastSetup resources");
}
