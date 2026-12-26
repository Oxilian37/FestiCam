//! Accès au processeur graphique, partagé par l'éditeur, l'aperçu et la sortie projecteur.

use std::cell::Cell;
use std::sync::{Arc, RwLock};

use anyhow::{Context, Result};
use winit::window::Window;

#[derive(Clone)]
pub struct Gpu {
    pub instance: Arc<wgpu::Instance>,
    pub adapter: Arc<wgpu::Adapter>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// wgpu refuse de reconfigurer une fenêtre pendant qu'un autre fil envoie du travail à la
    /// carte : les envois se partagent ce verrou, une reconfiguration le prend seule.
    envois: Arc<RwLock<()>>,
}

impl Gpu {
    pub fn envoyer(&self, commandes: impl IntoIterator<Item = wgpu::CommandBuffer>) {
        let _partage = self.envois.read().unwrap();
        self.queue.submit(commandes);
    }

    pub fn presenter(&self, image: wgpu::SurfaceTexture) {
        let _partage = self.envois.read().unwrap();
        self.queue.present(image);
    }

    fn configurer(
        &self,
        surface: &wgpu::Surface<'_>,
        config: &wgpu::SurfaceConfiguration,
    ) -> Result<()> {
        let _seul = self.envois.write().unwrap();
        let erreurs = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        surface.configure(&self.device, config);
        match pollster::block_on(erreurs.pop()) {
            Some(erreur) => Err(erreur).context("la carte graphique refuse la fenêtre"),
            None => Ok(()),
        }
    }

    pub fn nouveau(
        affichage: winit::event_loop::OwnedDisplayHandle,
        fenetre: Arc<Window>,
    ) -> Result<(Self, wgpu::Surface<'static>)> {
        let instance = wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(affichage)),
        );
        let surface = instance.create_surface(fenetre).context("surface de l'éditeur")?;
        Ok((Self::choisir(instance, Some(&surface))?, surface))
    }

    /// Pour les essais du rendu ; `None` si la machine n'a aucune carte utilisable.
    #[cfg(test)]
    pub fn sans_fenetre() -> Option<Self> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        Self::choisir(instance, None).ok()
    }

    fn choisir(instance: wgpu::Instance, surface: Option<&wgpu::Surface<'_>>) -> Result<Self> {
        let demander = |secours: bool| {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: secours,
                compatible_surface: surface,
                ..Default::default()
            }))
        };
        let adapter = demander(false)
            .or_else(|_| demander(true))
            .context("aucune carte graphique utilisable")?;
        log::info!("carte graphique : {:?}", adapter.get_info());
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("festicam"),
            // Les limites par défaut suffisent ; on demande seulement la taille de texture réelle
            // de la carte pour les écrans plus larges que 8192 pixels.
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .context("ouverture de la carte graphique")?;
        // Une image manquée vaut mieux qu'une diffusion arrêtée.
        device.on_uncaptured_error(Arc::new(|erreur| log::error!("carte graphique : {erreur}")));
        Ok(Self {
            instance: Arc::new(instance),
            adapter: Arc::new(adapter),
            device,
            queue,
            envois: Arc::default(),
        })
    }

    pub fn nom_carte(&self) -> String {
        let info = self.adapter.get_info();
        format!("{} ({:?})", info.name, info.backend)
    }
}

/// Une fenêtre et la surface dans laquelle on y dessine.
pub struct Sortie {
    surface: wgpu::Surface<'static>,
    pub config: wgpu::SurfaceConfiguration,
    /// Faux après un refus de la carte : demander une image à la surface ferait alors paniquer wgpu.
    prete: Cell<bool>,
}

impl Sortie {
    pub fn nouvelle(
        gpu: &Gpu,
        surface: wgpu::Surface<'static>,
        taille: (u32, u32),
        synchro_ecran: bool,
    ) -> Result<Self> {
        let capacites = surface.get_capabilities(&gpu.adapter);
        // Les fondus et egui travaillent en valeurs sRGB : pas de conversion par la surface.
        let format = capacites
            .formats
            .iter()
            .copied()
            .find(|f| {
                matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm)
            })
            .or_else(|| capacites.formats.first().copied())
            .context("aucun format d'affichage")?;
        let mut config = surface
            .get_default_config(&gpu.adapter, taille.0.max(1), taille.1.max(1))
            .context("surface incompatible avec la carte graphique")?;
        config.format = format;
        config.view_formats = vec![format];
        config.present_mode = if synchro_ecran {
            wgpu::PresentMode::AutoVsync
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        gpu.configurer(&surface, &config)?;
        Ok(Self { surface, config, prete: Cell::new(true) })
    }

    pub fn redimensionner(&mut self, gpu: &Gpu, largeur: u32, hauteur: u32) {
        if largeur == 0 || hauteur == 0 {
            return;
        }
        self.config.width = largeur;
        self.config.height = hauteur;
        self.configurer(gpu);
    }

    fn configurer(&self, gpu: &Gpu) {
        let resultat = gpu.configurer(&self.surface, &self.config);
        if let Err(erreur) = &resultat
            && self.prete.get()
        {
            log::error!("{erreur:#}");
        }
        self.prete.set(resultat.is_ok());
    }

    /// Image à remplir, ou `None` si la fenêtre n'est pas affichable pour l'instant.
    pub fn image(&self, gpu: &Gpu) -> Option<wgpu::SurfaceTexture> {
        use wgpu::CurrentSurfaceTexture as Etat;
        if !self.prete.get() {
            self.configurer(gpu);
            return None;
        }
        match self.surface.get_current_texture() {
            Etat::Success(image) | Etat::Suboptimal(image) => Some(image),
            Etat::Outdated | Etat::Lost | Etat::Validation => {
                self.configurer(gpu);
                None
            }
            Etat::Timeout | Etat::Occluded => None,
        }
    }
}
