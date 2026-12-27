//! Gives rbeaver.exe its icon and version details in Windows Explorer.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon/rbeaver.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icon/rbeaver.ico");
        res.set("ProductName", "RBeaver").set("FileDescription", "RBeaver").set("CompanyName", "Tanmay Singh");
        res.compile().expect("embed the Windows icon");
    }
}
