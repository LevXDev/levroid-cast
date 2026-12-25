fn main() {
    println!("cargo:rerun-if-changed=../../assets/levroid.ico");
    println!("cargo:rerun-if-changed=../../assets/logo.png");
    let mut res = winresource::WindowsResource::new();
    res.set_icon("../../assets/levroid.ico");
    res.set("ProductName", "Levroid Cast");
    res.set("FileDescription", "Levroid Cast — Android 1080p 60fps Screen Mirroring (Wi-Fi & USB)");
    res.set("CompanyName", "Levser");
    res.set("LegalCopyright", "Apache-2.0");
    res.set("OriginalFilename", "LevroidCast.exe");
    res.set_manifest(
        r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
<requestedExecutionLevel level="asInvoker" uiAccess="false"/>
</requestedPrivileges></security></trustInfo>
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
<supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
</application></compatibility></assembly>"#,
    );
    res.compile().expect("failed to compile LevroidCast resources");
}
