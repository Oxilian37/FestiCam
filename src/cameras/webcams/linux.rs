//! Webcams Video4Linux : `/dev/video*`, décrites par `/sys/class/video4linux`.

use std::ffi::c_ulong;
use std::fs::File;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use super::{Mode, meilleur_mode};
use crate::cameras::Camera;

const CAPTURE_VIDEO: u32 = 0x0000_0001;
const CAPACITES_PAR_NOEUD: u32 = 0x8000_0000;

pub fn enumerer() -> Vec<Camera> {
    let Ok(entrees) = std::fs::read_dir("/sys/class/video4linux") else { return Vec::new() };
    let mut cameras: Vec<Camera> = entrees
        .flatten()
        .filter_map(|entree| {
            let noeud = entree.file_name().into_string().ok()?;
            let acces = format!("/dev/{noeud}");
            if !filme(Path::new(&acces), &entree.path()) {
                return None;
            }
            let nom_systeme = lire(&entree.path().join("name"))?;
            Some(Camera { id: identifiant(&entree.path(), &nom_systeme), nom_systeme, acces })
        })
        .collect();
    // Une webcam peut exposer plusieurs nœuds équivalents : on garde le premier.
    cameras.sort_by_key(|c| (c.id.clone(), c.acces.len(), c.acces.clone()));
    cameras.dedup_by(|a, b| a.id == b.id);
    cameras
}

fn lire(chemin: &Path) -> Option<String> {
    Some(std::fs::read_to_string(chemin).ok()?.trim().to_string())
}

/// `usb:<fabricant>:<produit>:<série>:<interface>@<prise>`, ou `fixe:<nom>@<emplacement>`.
fn identifiant(noeud: &Path, nom: &str) -> String {
    let appareil = std::fs::canonicalize(noeud.join("device")).unwrap_or_default();
    let interface = lire(&appareil.join("bInterfaceNumber")).unwrap_or_default();
    let usb: Option<PathBuf> =
        appareil.ancestors().find(|p| p.join("idVendor").is_file()).map(Path::to_path_buf);
    match usb {
        Some(usb) => {
            let champ =
                |nom: &str| lire(&usb.join(nom)).unwrap_or_default().replace(['@', ':'], "");
            let prise = usb.file_name().unwrap_or_default().to_string_lossy();
            format!(
                "usb:{}:{}:{}:{interface}@{prise}",
                champ("idVendor"),
                champ("idProduct"),
                champ("serial")
            )
        }
        None => {
            let lieu = appareil.file_name().or(noeud.file_name()).unwrap_or_default();
            format!("fixe:{}@{}", nom.replace('@', ""), lieu.to_string_lossy())
        }
    }
}

fn ouvrir(chemin: &Path) -> std::io::Result<File> {
    std::fs::OpenOptions::new().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(chemin)
}

/// Écarte les nœuds de métadonnées et les sorties vidéo. Un nœud dont l'accès est refusé est
/// gardé : son ouverture expliquera le refus.
fn filme(chemin: &Path, noeud: &Path) -> bool {
    let premier = lire(&noeud.join("index")).is_none_or(|index| index == "0");
    let Ok(fichier) = ouvrir(chemin) else { return premier };
    #[repr(C)]
    struct Capacites {
        pilote: [u8; 16],
        carte: [u8; 32],
        bus: [u8; 32],
        version: u32,
        toutes: u32,
        noeud: u32,
        reserve: [u32; 3],
    }
    const VIDIOC_QUERYCAP: c_ulong = 0x8068_5600;
    // SAFETY : la structure a la taille et la disposition attendues par VIDIOC_QUERYCAP, et ne
    // contient que des entiers, pour lesquels zéro est valide.
    let capacites = unsafe {
        let mut capacites: Capacites = std::mem::zeroed();
        if libc::ioctl(fichier.as_raw_fd(), VIDIOC_QUERYCAP as _, &mut capacites) < 0 {
            return false;
        }
        capacites
    };
    let utiles = if capacites.toutes & CAPACITES_PAR_NOEUD != 0 {
        capacites.noeud
    } else {
        capacites.toutes
    };
    utiles & CAPTURE_VIDEO != 0
}

pub fn arguments(acces: &str) -> Vec<Vec<String>> {
    let base = |options: &[String]| {
        let mut arguments = vec!["-f".to_string(), "v4l2".into()];
        arguments.extend_from_slice(options);
        arguments.extend(["-i".to_string(), acces.to_string()]);
        arguments
    };
    let mut essais = Vec::new();
    if let Some(mode) =
        ouvrir(Path::new(acces)).ok().as_ref().map(modes).as_deref().and_then(meilleur_mode)
    {
        log::info!("{acces} : {mode:?}");
        essais.push(base(&[
            "-input_format".into(),
            mode.format.clone(),
            "-video_size".into(),
            format!("{}x{}", mode.largeur, mode.hauteur),
            "-framerate".into(),
            mode.cadence.to_string(),
        ]));
    }
    // Réglages laissés à la webcam si le mode choisi est refusé.
    essais.push(base(&[]));
    essais
}

#[repr(C)]
struct DescriptionFormat {
    index: u32,
    genre: u32,
    options: u32,
    description: [u8; 32],
    format: u32,
    reserve: [u32; 4],
}

#[repr(C)]
struct DescriptionTaille {
    index: u32,
    format: u32,
    genre: u32,
    /// Largeur et hauteur, ou bornes et pas quand la taille est réglable.
    valeurs: [u32; 6],
    reserve: [u32; 2],
}

#[repr(C)]
struct DescriptionCadence {
    index: u32,
    format: u32,
    largeur: u32,
    hauteur: u32,
    genre: u32,
    /// Durée d'une image en fraction de seconde.
    valeurs: [u32; 6],
    reserve: [u32; 2],
}

fn modes(fichier: &File) -> Vec<Mode> {
    const VIDIOC_ENUM_FMT: c_ulong = 0xC040_5602;
    const VIDIOC_ENUM_FRAMESIZES: c_ulong = 0xC02C_564A;
    const VIDIOC_ENUM_FRAMEINTERVALS: c_ulong = 0xC034_564B;
    const DISCRET: u32 = 1;

    fn interroger<T>(fichier: &File, requete: c_ulong, description: &mut T) -> bool {
        // SAFETY : chaque structure a la disposition attendue par sa requête, vérifiée par le test
        // `tailles_des_structures`.
        unsafe { libc::ioctl(fichier.as_raw_fd(), requete as _, description) == 0 }
    }

    let mut modes = Vec::new();
    for index in 0..64 {
        // SAFETY : uniquement des entiers, zéro est valide.
        let mut format: DescriptionFormat = unsafe { std::mem::zeroed() };
        (format.index, format.genre) = (index, 1);
        if !interroger(fichier, VIDIOC_ENUM_FMT, &mut format) {
            break;
        }
        let Some((nom, compresse)) = nom_ffmpeg(&format.format.to_le_bytes()) else { continue };
        for index in 0..128 {
            // SAFETY : idem.
            let mut taille: DescriptionTaille = unsafe { std::mem::zeroed() };
            (taille.index, taille.format) = (index, format.format);
            if !interroger(fichier, VIDIOC_ENUM_FRAMESIZES, &mut taille) {
                break;
            }
            let tailles = if taille.genre == DISCRET {
                vec![(taille.valeurs[0], taille.valeurs[1])]
            } else {
                // Taille libre : la plus courante qui entre dans les bornes et respecte le pas.
                let [min_l, max_l, pas_l, min_h, max_h, pas_h] = taille.valeurs;
                [(1920, 1080), (1280, 720), (640, 480)]
                    .into_iter()
                    .filter(|(l, h)| {
                        (min_l..=max_l).contains(l)
                            && (min_h..=max_h).contains(h)
                            && (l - min_l) % pas_l.max(1) == 0
                            && (h - min_h) % pas_h.max(1) == 0
                    })
                    .collect()
            };
            for (largeur, hauteur) in tailles {
                let mut cadences = Vec::new();
                for index in 0..64 {
                    // SAFETY : idem.
                    let mut cadence: DescriptionCadence = unsafe { std::mem::zeroed() };
                    (cadence.index, cadence.format) = (index, format.format);
                    (cadence.largeur, cadence.hauteur) = (largeur, hauteur);
                    if !interroger(fichier, VIDIOC_ENUM_FRAMEINTERVALS, &mut cadence) {
                        break;
                    }
                    let [numerateur, denominateur, ..] = cadence.valeurs;
                    if cadence.genre != DISCRET {
                        cadences.push(30.0);
                        break;
                    }
                    if numerateur > 0 {
                        cadences.push(denominateur as f64 / numerateur as f64);
                    }
                }
                if cadences.is_empty() {
                    cadences.push(30.0);
                }
                modes.extend(cadences.into_iter().map(|cadence| Mode {
                    format: nom.into(),
                    compresse,
                    largeur,
                    hauteur,
                    cadence,
                }));
            }
        }
    }
    modes
}

fn nom_ffmpeg(code: &[u8; 4]) -> Option<(&'static str, bool)> {
    Some(match code {
        b"MJPG" | b"JPEG" => ("mjpeg", true),
        b"H264" => ("h264", true),
        b"YUYV" => ("yuyv422", false),
        b"UYVY" => ("uyvy422", false),
        b"NV12" => ("nv12", false),
        b"YU12" => ("yuv420p", false),
        b"RGB3" => ("rgb24", false),
        b"BGR3" => ("bgr24", false),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tailles_des_structures() {
        assert_eq!(size_of::<DescriptionFormat>(), 64);
        assert_eq!(size_of::<DescriptionTaille>(), 44);
        assert_eq!(size_of::<DescriptionCadence>(), 52);
    }

    #[test]
    fn identifiant_usb_lu_dans_sysfs() {
        let racine = tempfile::tempdir().unwrap();
        let usb = racine.path().join("devices/usb1/1-2");
        let interface = usb.join("1-2:1.0");
        let noeud = interface.join("video4linux/video0");
        std::fs::create_dir_all(&noeud).unwrap();
        std::os::unix::fs::symlink(&interface, noeud.join("device")).unwrap();
        std::fs::write(interface.join("bInterfaceNumber"), "00\n").unwrap();
        for (nom, valeur) in [("idVendor", "046d\n"), ("idProduct", "0825\n"), ("serial", "A1B2\n")]
        {
            std::fs::write(usb.join(nom), valeur).unwrap();
        }
        assert_eq!(identifiant(&noeud, "Webcam"), "usb:046d:0825:A1B2:00@1-2");
        std::fs::remove_file(usb.join("serial")).unwrap();
        assert_eq!(identifiant(&noeud, "Webcam"), "usb:046d:0825::00@1-2");
    }

    /// Vraie capture V4L2, lancée en intégration continue avec une caméra virtuelle du noyau.
    #[test]
    #[ignore = "demande une caméra : cargo test -- --ignored camera_v4l2"]
    fn camera_v4l2() {
        use crate::cameras::webcams::Webcams;
        use crate::cameras::{Cameras, Etat};
        use std::collections::BTreeSet;
        use std::time::{Duration, Instant};

        let trouvees = enumerer();
        println!("caméras : {trouvees:#?}");
        let id = trouvees.first().expect("aucune caméra").id.clone();
        for essai in arguments(&trouvees[0].acces) {
            println!("essai : {essai:?}");
        }
        let mut cameras =
            Cameras::avec(vec![std::sync::Arc::new(Webcams)], crate::cameras::sans_telephone());
        let voulues = BTreeSet::from([id.clone()]);
        let debut = Instant::now();
        let mut recues = 0;
        while recues < 30 {
            cameras.entretenir(&voulues);
            for (_, image) in cameras.images() {
                if recues == 0 {
                    println!("première image après {:?} : {image:?}", debut.elapsed());
                }
                recues += 1;
            }
            assert!(debut.elapsed() < Duration::from_secs(30), "{:?}", cameras.etat(&id));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(cameras.etat(&id), Etat::Active);

        // Le script d'intégration crée ce fichier après avoir débranché la caméra virtuelle.
        let Some(signal) = std::env::var_os("FESTICAM_SIGNAL_DEBRANCHEMENT") else { return };
        std::fs::write(&signal, "pret").unwrap();
        let debut = Instant::now();
        while !matches!(cameras.etat(&id), Etat::Indisponible(_)) {
            cameras.entretenir(&voulues);
            cameras.images();
            assert!(debut.elapsed() < Duration::from_secs(20), "débranchement non détecté");
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("débranchement vu : {:?}", cameras.etat(&id));
        let debut = Instant::now();
        while cameras.etat(&id) != Etat::Active {
            cameras.entretenir(&voulues);
            cameras.images();
            assert!(debut.elapsed() < Duration::from_secs(30), "retour non détecté");
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("retour vu après {:?}", debut.elapsed());
    }
}
