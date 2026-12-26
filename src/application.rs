use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use crate::gpu::{Gpu, Sortie};

pub fn lancer() -> Result<()> {
    let mut arguments = std::env::args_os().skip(1);
    let mut verification = None;
    while let Some(argument) = arguments.next() {
        if argument == "--verifier" {
            verification = arguments.next().map(PathBuf::from);
        }
    }
    let boucle = EventLoop::new()?;
    let mut application =
        Application { editeur: None, verification, debut: Instant::now(), images: 0 };
    boucle.run_app(&mut application)?;
    Ok(())
}

struct Editeur {
    fenetre: Arc<Window>,
    gpu: Gpu,
    sortie: Sortie,
    contexte: egui::Context,
    entree: egui_winit::State,
    rendu: egui_wgpu::Renderer,
}

struct Application {
    editeur: Option<Editeur>,
    verification: Option<PathBuf>,
    debut: Instant,
    images: u32,
}

impl ApplicationHandler for Application {
    fn resumed(&mut self, boucle: &ActiveEventLoop) {
        if self.editeur.is_some() {
            return;
        }
        match Editeur::ouvrir(boucle) {
            Ok(editeur) => self.editeur = Some(editeur),
            Err(erreur) => {
                log::error!("démarrage impossible : {erreur:#}");
                std::process::exit(1);
            }
        }
    }

    fn window_event(&mut self, boucle: &ActiveEventLoop, _id: WindowId, evenement: WindowEvent) {
        let Some(editeur) = &mut self.editeur else { return };
        if editeur.entree.on_window_event(&editeur.fenetre, &evenement).repaint {
            editeur.fenetre.request_redraw();
        }
        match evenement {
            WindowEvent::CloseRequested => boucle.exit(),
            WindowEvent::Resized(taille) => {
                editeur.sortie.redimensionner(&editeur.gpu, taille.width, taille.height);
            }
            WindowEvent::RedrawRequested => {
                editeur.dessiner();
                self.images += 1;
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, boucle: &ActiveEventLoop) {
        if let (Some(chemin), Some(editeur)) = (&self.verification, &self.editeur)
            && self.debut.elapsed() > Duration::from_secs(5)
        {
            let rapport = serde_json::json!({
                "images_editeur": self.images,
                "carte_graphique": editeur.gpu.nom_carte(),
            });
            let ecrit = std::fs::write(chemin, format!("{rapport:#}\n"));
            std::process::exit(if ecrit.is_ok() && self.images > 10 { 0 } else { 1 });
        }
        if let Some(editeur) = &self.editeur {
            editeur.fenetre.request_redraw();
        }
        boucle.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(33)));
    }
}

impl Editeur {
    fn ouvrir(boucle: &ActiveEventLoop) -> Result<Self> {
        let fenetre = Arc::new(
            boucle.create_window(
                Window::default_attributes()
                    .with_title("FestiCam")
                    .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0)),
            )?,
        );
        let (gpu, surface) = Gpu::nouveau(boucle.owned_display_handle(), fenetre.clone())?;
        let taille = fenetre.inner_size();
        let sortie = Sortie::nouvelle(&gpu, surface, (taille.width, taille.height), false)?;
        let contexte = egui::Context::default();
        let entree = egui_winit::State::new(
            contexte.clone(),
            egui::ViewportId::ROOT,
            &fenetre,
            Some(fenetre.scale_factor() as f32),
            None,
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );
        let rendu = egui_wgpu::Renderer::new(&gpu.device, sortie.config.format, Default::default());
        Ok(Self { fenetre, gpu, sortie, contexte, entree, rendu })
    }

    fn dessiner(&mut self) {
        let saisie = self.entree.take_egui_input(&self.fenetre);
        let mut resultat = self.contexte.run_ui(saisie, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.heading("FestiCam");
                ui.label("Éditeur en construction.");
            });
        });
        self.entree
            .handle_platform_output(&self.fenetre, std::mem::take(&mut resultat.platform_output));
        let echelle = resultat.pixels_per_point;
        let triangles = self.contexte.tessellate(std::mem::take(&mut resultat.shapes), echelle);
        let mut textures = std::mem::take(&mut resultat.textures_delta);
        for (id, morceaux) in textures.set.drain() {
            for morceau in &morceaux {
                self.rendu.update_texture(&self.gpu.device, &self.gpu.queue, id, morceau);
            }
        }
        self.peindre(&triangles, echelle);
        for id in textures.free.drain() {
            self.rendu.free_texture(&id);
        }
    }

    fn peindre(&mut self, triangles: &[egui::ClippedPrimitive], echelle: f32) {
        let Some(image) = self.sortie.image(&self.gpu) else { return };
        let vue = image.texture.create_view(&Default::default());
        let ecran = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.sortie.config.width, self.sortie.config.height],
            pixels_per_point: echelle,
        };
        let mut encodeur = self.gpu.device.create_command_encoder(&Default::default());
        let mut commandes = self.rendu.update_buffers(
            &self.gpu.device,
            &self.gpu.queue,
            &mut encodeur,
            triangles,
            &ecran,
        );
        {
            let mut passe = encodeur
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("éditeur"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &vue,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            self.rendu.render(&mut passe, triangles, &ecran);
        }
        commandes.push(encodeur.finish());
        self.gpu.queue.submit(commandes);
        self.gpu.queue.present(image);
    }
}
