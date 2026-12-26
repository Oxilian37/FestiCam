//! Assemblage de l'image diffusée : cadrage du média courant et transition, calculés par la carte
//! graphique. L'aperçu et le projecteur montrent la même texture.

use std::collections::HashMap;

use crate::gpu::{Gpu, Sortie};
use crate::medias::{Format, Image};
use crate::modele::{Cadrage, Transition};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Une caméra garde la même texture d'un passage à l'autre ; un média en a une par vue.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Cle {
    Vue(u64),
    Camera(String),
}

struct Toile {
    taille: (u32, u32),
    texture: wgpu::Texture,
    vue: wgpu::TextureView,
    /// Plans Y, U, V et leur groupe, pour les images de vidéo et de caméra.
    plans: Option<([wgpu::Texture; 3], wgpu::BindGroup)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Couche {
    pub cle: Cle,
    pub cadrage: Cadrage,
}

/// Ce qu'il faut dessiner à un instant donné.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub principale: Option<Couche>,
    pub sortante: Option<(Couche, Transition, f32)>,
}

/// Une image composée : celle du projecteur, ou celle de l'éditeur.
pub struct Cible {
    pub taille: (u32, u32),
    #[cfg(test)]
    texture: wgpu::Texture,
    pub vue: wgpu::TextureView,
}

pub struct Compositeur {
    gpu: Gpu,
    conversion: wgpu::RenderPipeline,
    melange: wgpu::RenderPipeline,
    copie: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    nuanceur: wgpu::ShaderModule,
    filtre: wgpu::Sampler,
    parametres: wgpu::Buffer,
    vide: wgpu::TextureView,
    toiles: HashMap<Cle, Toile>,
}

impl Compositeur {
    pub fn nouveau(gpu: Gpu) -> Self {
        let nuanceur = gpu.device.create_shader_module(wgpu::include_wgsl!("composition.wgsl"));
        let conversion = chaine(&gpu, &nuanceur, "convertir", FORMAT);
        let melange = chaine(&gpu, &nuanceur, "melanger", FORMAT);
        let filtre = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let parametres = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mélange"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let vide = texture(&gpu, (1, 1), FORMAT).create_view(&Default::default());
        Self {
            gpu,
            conversion,
            melange,
            copie: None,
            nuanceur,
            filtre,
            parametres,
            vide,
            toiles: HashMap::new(),
        }
    }

    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    pub fn cible(&self, taille: (u32, u32)) -> Cible {
        let taille = (taille.0.max(1), taille.1.max(1));
        let texture = texture(&self.gpu, taille, FORMAT);
        let vue = texture.create_view(&Default::default());
        Cible {
            taille,
            #[cfg(test)]
            texture,
            vue,
        }
    }

    pub fn toile(&self, cle: &Cle) -> Option<(&wgpu::TextureView, (u32, u32))> {
        self.toiles.get(cle).map(|toile| (&toile.vue, toile.taille))
    }

    pub fn conserver(&mut self, garder: impl Fn(&Cle) -> bool) {
        self.toiles.retain(|cle, _| garder(cle));
    }

    /// Envoie une image à la carte graphique.
    pub fn charger(&mut self, cle: &Cle, image: &Image) {
        let taille = (image.largeur, image.hauteur);
        let yuv = image.format == Format::Yuv420;
        let convient = |toile: &Toile| toile.taille == taille && toile.plans.is_some() == yuv;
        if !self.toiles.get(cle).is_some_and(convient) {
            let toile = self.nouvelle_toile(taille, yuv);
            self.toiles.insert(cle.clone(), toile);
        }
        let toile = &self.toiles[cle];
        let Some((plans, groupe)) = &toile.plans else {
            self.ecrire(&toile.texture, &image.octets, taille, 4);
            return;
        };
        let moitie = (taille.0 / 2, taille.1 / 2);
        let (y, uv) = image.octets.split_at((taille.0 * taille.1) as usize);
        let (u, v) = uv.split_at((moitie.0 * moitie.1) as usize);
        self.ecrire(&plans[0], y, taille, 1);
        self.ecrire(&plans[1], u, moitie, 1);
        self.ecrire(&plans[2], v, moitie, 1);
        self.dessiner(&self.conversion, groupe, &toile.vue);
    }

    fn nouvelle_toile(&self, taille: (u32, u32), yuv: bool) -> Toile {
        let texture_finale = texture(&self.gpu, taille, FORMAT);
        let vue = texture_finale.create_view(&Default::default());
        let plans = yuv.then(|| {
            let moitie = (taille.0 / 2, taille.1 / 2);
            let plans = [taille, moitie, moitie]
                .map(|taille| texture(&self.gpu, taille, wgpu::TextureFormat::R8Unorm));
            let vues = [0, 1, 2].map(|i: usize| plans[i].create_view(&Default::default()));
            let groupe = self.groupe(
                &self.conversion,
                &[
                    wgpu::BindingResource::Sampler(&self.filtre),
                    wgpu::BindingResource::TextureView(&vues[0]),
                    wgpu::BindingResource::TextureView(&vues[1]),
                    wgpu::BindingResource::TextureView(&vues[2]),
                ],
            );
            (plans, groupe)
        });
        Toile { taille, texture: texture_finale, vue, plans }
    }

    fn ecrire(&self, texture: &wgpu::Texture, octets: &[u8], taille: (u32, u32), par_pixel: u32) {
        self.gpu.queue.write_texture(
            texture.as_image_copy(),
            octets,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(taille.0 * par_pixel),
                rows_per_image: None,
            },
            texture.size(),
        );
    }

    fn groupe(
        &self,
        chaine: &wgpu::RenderPipeline,
        ressources: &[wgpu::BindingResource<'_>],
    ) -> wgpu::BindGroup {
        let entrees: Vec<_> = ressources
            .iter()
            .enumerate()
            .map(|(i, ressource)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: ressource.clone(),
            })
            .collect();
        self.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &chaine.get_bind_group_layout(0),
            entries: &entrees,
        })
    }

    fn dessiner(
        &self,
        chaine: &wgpu::RenderPipeline,
        groupe: &wgpu::BindGroup,
        cible: &wgpu::TextureView,
    ) {
        let mut encodeur = self.gpu.device.create_command_encoder(&Default::default());
        {
            let mut passe = encodeur.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: cible,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            passe.set_pipeline(chaine);
            passe.set_bind_group(0, groupe, &[]);
            passe.draw(0..3, 0..1);
        }
        self.gpu.queue.submit([encodeur.finish()]);
    }

    pub fn composer(&self, cible: &Cible, scene: &Scene) {
        let place = |couche: Option<&Couche>| match couche
            .and_then(|c| Some((self.toiles.get(&c.cle)?, c.cadrage)))
        {
            Some((toile, cadrage)) => {
                let (x, y) = echelle(toile.taille, cible.taille, cadrage);
                (&toile.vue, [x, y, 1.0])
            }
            None => (&self.vide, [1.0, 1.0, 0.0]),
        };
        let (arrivante, a) = place(scene.principale.as_ref());
        let (sortante, s) = place(scene.sortante.as_ref().map(|(couche, _, _)| couche));
        let (genre, avancement) = match &scene.sortante {
            Some((_, Transition::Fondu, t)) => (1.0, *t),
            Some((_, Transition::FonduNoir, t)) => (2.0, *t),
            Some((_, Transition::Balayage, t)) => (3.0, *t),
            Some((_, Transition::Coupe, _)) | None => (0.0, 1.0),
        };
        let valeurs = [a[0], a[1], a[2], avancement, s[0], s[1], s[2], genre];
        self.gpu.queue.write_buffer(&self.parametres, 0, bytemuck::cast_slice(&valeurs));
        let groupe = self.groupe(
            &self.melange,
            &[
                wgpu::BindingResource::Sampler(&self.filtre),
                wgpu::BindingResource::TextureView(arrivante),
                wgpu::BindingResource::TextureView(sortante),
                self.parametres.as_entire_binding(),
            ],
        );
        self.dessiner(&self.melange, &groupe, &cible.vue);
    }

    /// Montre l'image composée sur le projecteur. Renvoie faux si la fenêtre n'est pas prête.
    pub fn projeter(&mut self, cible: &Cible, projecteur: &Sortie) -> bool {
        let Some(image) = projecteur.image(&self.gpu) else { return false };
        let format = projecteur.config.format;
        if self.copie.as_ref().is_none_or(|(f, _)| *f != format) {
            self.copie = Some((format, chaine(&self.gpu, &self.nuanceur, "copier", format)));
        }
        let (_, copie) = self.copie.as_ref().expect("créée juste au-dessus");
        let groupe = self.groupe(
            copie,
            &[
                wgpu::BindingResource::Sampler(&self.filtre),
                wgpu::BindingResource::TextureView(&cible.vue),
            ],
        );
        self.dessiner(copie, &groupe, &image.texture.create_view(&Default::default()));
        self.gpu.queue.present(image);
        true
    }
}

/// Facteurs qui placent le média dans la sortie, autour du centre.
fn echelle(media: (u32, u32), sortie: (u32, u32), cadrage: Cadrage) -> (f32, f32) {
    let forme = |(largeur, hauteur): (u32, u32)| largeur as f32 / hauteur.max(1) as f32;
    let rapport = forme(media) / forme(sortie);
    // Un pixel d'arrondi ne doit pas laisser un liseré noir au bord.
    if (rapport - 1.0).abs() < 0.003 {
        return (1.0, 1.0);
    }
    match (cadrage, rapport > 1.0) {
        (Cadrage::Entier, true) => (1.0, rapport),
        (Cadrage::Entier, false) => (1.0 / rapport, 1.0),
        (Cadrage::Rempli, true) => (1.0 / rapport, 1.0),
        (Cadrage::Rempli, false) => (1.0, rapport),
    }
}

fn texture(gpu: &Gpu, taille: (u32, u32), format: wgpu::TextureFormat) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: taille.0.max(1),
            height: taille.1.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

fn chaine(
    gpu: &Gpu,
    nuanceur: &wgpu::ShaderModule,
    fragment: &str,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fragment),
        layout: None,
        vertex: wgpu::VertexState {
            module: nuanceur,
            entry_point: Some("plein_ecran"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: nuanceur,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echelles_de_cadrage() {
        let hd = (1920, 1080);
        assert_eq!(echelle((1280, 720), hd, Cadrage::Entier), (1.0, 1.0));
        // Une image 4:3 en entier occupe les trois quarts de la largeur.
        let (x, y) = echelle((1440, 1080), hd, Cadrage::Entier);
        assert!((x - 4.0 / 3.0).abs() < 1e-4 && y == 1.0);
        // Remplie, elle perd le haut et le bas.
        let (x, y) = echelle((1440, 1080), hd, Cadrage::Rempli);
        assert!(x == 1.0 && (y - 0.75).abs() < 1e-4);
    }

    fn unie(largeur: u32, hauteur: u32, rgb: [u8; 3]) -> Image {
        let pixel = [rgb[0], rgb[1], rgb[2], 255];
        let octets = pixel.repeat((largeur * hauteur) as usize);
        Image { largeur, hauteur, format: Format::Rgba, octets }
    }

    /// Couleur au point donné, en fraction de l'image composée.
    fn pixel(c: &Compositeur, cible: &Cible, x: f32, y: f32) -> [u8; 3] {
        let (largeur, hauteur) = cible.taille;
        let ligne = (largeur * 4).next_multiple_of(256);
        let tampon = c.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(ligne * hauteur),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encodeur = c.gpu.device.create_command_encoder(&Default::default());
        encodeur.copy_texture_to_buffer(
            cible.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &tampon,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(ligne),
                    rows_per_image: None,
                },
            },
            cible.texture.size(),
        );
        c.gpu.queue.submit([encodeur.finish()]);
        tampon.slice(..).map_async(wgpu::MapMode::Read, |resultat| resultat.unwrap());
        c.gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let octets = tampon.slice(..).get_mapped_range().unwrap();
        let debut =
            (y * hauteur as f32) as usize * ligne as usize + (x * largeur as f32) as usize * 4;
        [octets[debut], octets[debut + 1], octets[debut + 2]]
    }

    fn proche(a: [u8; 3], b: [u8; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3)
    }

    #[test]
    fn rendu_du_cadrage_des_transitions_et_des_couleurs_video() {
        let Some(gpu) = Gpu::sans_fenetre() else {
            eprintln!("aucune carte graphique : essai ignoré");
            return;
        };
        let mut c = Compositeur::nouveau(gpu);
        let cible = c.cible((320, 180));
        let couche = |n, cadrage| Couche { cle: Cle::Vue(n), cadrage };
        const ROUGE: [u8; 3] = [200, 0, 0];
        const BLEU: [u8; 3] = [0, 0, 200];
        c.charger(&Cle::Vue(1), &unie(90, 90, ROUGE));
        c.charger(&Cle::Vue(2), &unie(320, 180, BLEU));

        let seule = |cadrage| Scene { principale: Some(couche(1, cadrage)), sortante: None };
        c.composer(&cible, &seule(Cadrage::Entier));
        assert!(proche(pixel(&c, &cible, 0.5, 0.5), ROUGE));
        assert!(proche(pixel(&c, &cible, 0.05, 0.5), [0; 3]), "bande noire à gauche");
        c.composer(&cible, &seule(Cadrage::Rempli));
        assert!(proche(pixel(&c, &cible, 0.05, 0.5), ROUGE), "écran rempli");

        let passage = |genre, t| Scene {
            principale: Some(couche(2, Cadrage::Entier)),
            sortante: Some((couche(1, Cadrage::Rempli), genre, t)),
        };
        c.composer(&cible, &passage(Transition::Fondu, 0.25));
        assert!(proche(pixel(&c, &cible, 0.5, 0.5), [150, 0, 50]));
        c.composer(&cible, &passage(Transition::FonduNoir, 0.25));
        assert!(proche(pixel(&c, &cible, 0.5, 0.5), [100, 0, 0]));
        c.composer(&cible, &passage(Transition::FonduNoir, 0.75));
        assert!(proche(pixel(&c, &cible, 0.5, 0.5), [0, 0, 100]));
        c.composer(&cible, &passage(Transition::Balayage, 0.4));
        assert!(
            proche(pixel(&c, &cible, 0.2, 0.5), BLEU) && proche(pixel(&c, &cible, 0.8, 0.5), ROUGE)
        );

        // Rouge pur en BT.709 plage réduite.
        let mut octets = vec![63; 64 * 36];
        octets.extend(vec![102; 32 * 18]);
        octets.extend(vec![240; 32 * 18]);
        let video = Image { largeur: 64, hauteur: 36, format: Format::Yuv420, octets };
        c.charger(&Cle::Camera("a".into()), &video);
        c.composer(
            &cible,
            &Scene {
                principale: Some(Couche { cle: Cle::Camera("a".into()), cadrage: Cadrage::Entier }),
                sortante: None,
            },
        );
        assert!(
            proche(pixel(&c, &cible, 0.5, 0.5), [255, 0, 0]),
            "{:?}",
            pixel(&c, &cible, 0.5, 0.5)
        );
        c.composer(&cible, &Scene::default());
        assert_eq!(pixel(&c, &cible, 0.5, 0.5), [0; 3]);
    }
}
