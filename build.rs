fn main() {
    println!("cargo:rerun-if-changed=assets/icones/festicam.ico");
    #[cfg(windows)]
    {
        let mut ressources = winresource::WindowsResource::new();
        ressources.set_icon("assets/icones/festicam.ico");
        ressources.set("ProductName", "FestiCam");
        ressources.set("FileDescription", "FestiCam");
        if let Err(erreur) = ressources.compile() {
            println!("cargo:warning=icône non intégrée : {erreur}");
        }
    }
}
