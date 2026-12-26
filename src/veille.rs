//! Empêche la mise en veille de l'ordinateur et l'extinction des écrans pendant la diffusion.

use keepawake::{Builder, KeepAwake};

/// Actif tant que cette valeur existe. À créer dans le fil principal : Windows rattache la
/// demande au fil qui l'a faite.
pub struct SansVeille {
    _demandes: Vec<KeepAwake>,
}

impl SansVeille {
    pub fn demander() -> Self {
        let demander = |ecran: bool, systeme: bool| {
            Builder::default()
                .display(ecran)
                .idle(systeme)
                .sleep(systeme)
                .reason("Diffusion en cours")
                .app_name("FestiCam")
                .app_reverse_domain("fr.festicam.FestiCam")
                .create()
                .inspect_err(|erreur| log::warn!("blocage de la veille : {erreur}"))
                .ok()
        };
        // Sous Linux, l'écran et le système se demandent à deux services différents : l'absence de
        // l'un ne doit pas empêcher l'autre.
        let demandes = if cfg!(target_os = "linux") {
            vec![demander(true, false), demander(false, true)]
        } else {
            vec![demander(true, true)]
        };
        Self { _demandes: demandes.into_iter().flatten().collect() }
    }
}
