//! Accès au processeur graphique, partagé par l'éditeur, l'aperçu et la sortie projecteur.

use std::sync::Arc;

use anyhow::{Context, Result};
use winit::window::Window;

#[derive(Clone)]
pub struct Gpu {
    pub instance: Arc<wgpu::Instance>,
    pub adapter: Arc<wgpu::Adapter>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl Gpu {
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
        Ok(Self { instance: Arc::new(instance), adapter: Arc::new(adapter), device, queue })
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
        surface.configure(&gpu.device, &config);
        Ok(Self { surface, config })
    }

    pub fn redimensionner(&mut self, gpu: &Gpu, largeur: u32, hauteur: u32) {
        if largeur == 0 || hauteur == 0 {
            return;
        }
        self.config.width = largeur;
        self.config.height = hauteur;
        self.surface.configure(&gpu.device, &self.config);
    }

    /// Image à remplir, ou `None` si la fenêtre n'est pas affichable pour l'instant.
    pub fn image(&self, gpu: &Gpu) -> Option<wgpu::SurfaceTexture> {
        use wgpu::CurrentSurfaceTexture as Etat;
        match self.surface.get_current_texture() {
            Etat::Success(image) | Etat::Suboptimal(image) => Some(image),
            Etat::Outdated | Etat::Lost => {
                self.surface.configure(&gpu.device, &self.config);
                None
            }
            Etat::Timeout | Etat::Occluded | Etat::Validation => None,
        }
    }
}
