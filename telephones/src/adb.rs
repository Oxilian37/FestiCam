//! Client du serveur `adb`, et recherche du programme `adb`.
//!
//! Le protocole du serveur est décrit dans AOSP, `packages/modules/adb/SERVICES.TXT` et
//! `OVERVIEW.TXT`.

use std::env;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

const PORT: u16 = 5037;
const DELAI: Duration = Duration::from_secs(5);
#[cfg(windows)]
const PROGRAMME: &str = "adb.exe";
#[cfg(not(windows))]
const PROGRAMME: &str = "adb";

#[derive(Debug, thiserror::Error)]
pub enum ErreurAdb {
    #[error("adb est introuvable")]
    Introuvable,
    #[error("adb ne démarre pas : {0}")]
    Demarrage(String),
    #[error("adb refuse : {0}")]
    Refus(String),
    #[error("adb : {0}")]
    Connexion(#[from] io::Error),
}

/// Un appareil vu par le serveur `adb`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appareil {
    pub serie: String,
    /// `device` quand il est utilisable, `unauthorized`, `offline`, `no permissions`…
    pub etat: String,
    pub modele: Option<String>,
    /// Numéro donné par le serveur à chaque branchement. Il distingue deux téléphones qui ont le
    /// même numéro de série, ce qui arrive sur des modèles bon marché.
    pub transport: Option<u64>,
}

pub struct Adb {
    adresse: SocketAddr,
    chemin: Option<PathBuf>,
    serveur: Mutex<Serveur>,
}

#[derive(Default)]
struct Serveur {
    /// Ce programme a lancé le serveur : lui seul doit alors l'arrêter.
    lance: bool,
    /// Le programme se termine : ne plus lancer de serveur.
    ferme: bool,
}

impl Adb {
    /// `chemin` impose un programme `adb` ; sinon il est cherché.
    pub fn nouveau(chemin: Option<PathBuf>) -> Self {
        let port = env::var("ANDROID_ADB_SERVER_PORT").ok().and_then(|p| p.parse().ok());
        Self::sur_port(chemin.or_else(chercher), port.unwrap_or(PORT))
    }

    pub fn sur_port(chemin: Option<PathBuf>, port: u16) -> Self {
        Self {
            adresse: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            chemin,
            serveur: Mutex::default(),
        }
    }

    /// Se relie au serveur, en le lançant au besoin.
    ///
    /// Un serveur déjà présent est repris tel quel : lancer `adb start-server` d'une autre version
    /// l'arrêterait et couperait les autres logiciels qui s'en servent.
    fn relier(&self) -> Result<TcpStream, ErreurAdb> {
        if let Ok(flux) = self.tenter() {
            return Ok(flux);
        }
        let mut serveur = self.serveur.lock().unwrap();
        if let Ok(flux) = self.tenter() {
            return Ok(flux);
        }
        if serveur.ferme {
            return Err(ErreurAdb::Demarrage("arrêt en cours".into()));
        }
        let chemin = self.chemin.as_deref().ok_or(ErreurAdb::Introuvable)?;
        let statut = self
            .commande(chemin)
            .arg("start-server")
            .status()
            .map_err(|e| ErreurAdb::Demarrage(e.to_string()))?;
        if !statut.success() {
            return Err(ErreurAdb::Demarrage(statut.to_string()));
        }
        serveur.lance = true;
        Ok(self.tenter()?)
    }

    fn tenter(&self) -> io::Result<TcpStream> {
        let flux = TcpStream::connect_timeout(&self.adresse, DELAI)?;
        flux.set_nodelay(true)?;
        flux.set_read_timeout(Some(DELAI))?;
        flux.set_write_timeout(Some(DELAI))?;
        Ok(flux)
    }

    fn commande(&self, chemin: &Path) -> Command {
        let mut commande = Command::new(chemin);
        commande.arg("-P").arg(self.adresse.port().to_string());
        // Le serveur survit à la commande : s'il héritait de nos tuyaux, ils ne se fermeraient pas.
        commande.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            commande.creation_flags(CREATE_NO_WINDOW);
        }
        commande
    }

    /// Suit les branchements. Chaque lecture donne la liste complète des appareils.
    pub fn suivre(&self) -> Result<Suivi, ErreurAdb> {
        let mut flux = self.relier()?;
        demander(&mut flux, "host:track-devices-l")?;
        flux.set_read_timeout(None)?;
        Ok(Suivi(flux))
    }

    /// Lance `adb` pour cet appareil (`-t` ou `-s`) et renvoie sa sortie.
    pub fn executer(&self, appareil: &Appareil, arguments: &[&str]) -> Result<String, ErreurAdb> {
        self.relier()?;
        let chemin = self.chemin.clone().or_else(chercher).ok_or(ErreurAdb::Introuvable)?;
        let mut commande = self.commande(&chemin);
        commande.stdout(Stdio::piped()).stderr(Stdio::piped());
        match appareil.transport {
            Some(numero) => {
                commande.arg("-t").arg(numero.to_string());
            }
            None => {
                commande.arg("-s").arg(&appareil.serie);
            }
        }
        commande.args(arguments);
        let sortie = commande.output().map_err(|e| ErreurAdb::Demarrage(e.to_string()))?;
        let texte = String::from_utf8_lossy(&sortie.stdout).into_owned()
            + &String::from_utf8_lossy(&sortie.stderr);
        if sortie.status.success() {
            Ok(texte)
        } else {
            Err(ErreurAdb::Refus(texte.trim().to_owned()))
        }
    }

    /// Ouvre un service de l'appareil, par exemple `localabstract:nom`.
    pub fn ouvrir(&self, appareil: &Appareil, service: &str) -> Result<TcpStream, ErreurAdb> {
        let mut flux = self.relier()?;
        let cible = match appareil.transport {
            Some(numero) => format!("host:transport-id:{numero}"),
            None => format!("host:transport:{}", appareil.serie),
        };
        demander(&mut flux, &cible)?;
        demander(&mut flux, service)?;
        Ok(flux)
    }

    /// Arrête le serveur si ce programme l'a lancé. Sous Windows, un serveur resté en marche
    /// empêcherait de mettre à jour ou de désinstaller.
    pub fn fermer(&self) {
        let mut serveur = self.serveur.lock().unwrap();
        serveur.ferme = true;
        if std::mem::take(&mut serveur.lance)
            && let Ok(mut flux) = self.tenter()
        {
            let _ = demander(&mut flux, "host:kill");
        }
    }
}

pub struct Suivi(TcpStream);

impl Suivi {
    /// Attend le prochain changement.
    pub fn attendre(&mut self) -> Result<Vec<Appareil>, ErreurAdb> {
        Ok(lire_texte(&mut self.0)?.lines().filter_map(lire_appareil).collect())
    }

    /// Permet d'interrompre [`Suivi::attendre`] depuis un autre fil.
    pub fn cloner_flux(&self) -> io::Result<TcpStream> {
        self.0.try_clone()
    }
}

fn demander(flux: &mut TcpStream, service: &str) -> Result<(), ErreurAdb> {
    flux.write_all(format!("{:04x}{service}", service.len()).as_bytes())?;
    let mut reponse = [0; 4];
    flux.read_exact(&mut reponse)?;
    match &reponse {
        b"OKAY" => Ok(()),
        b"FAIL" => Err(ErreurAdb::Refus(lire_texte(flux)?)),
        _ => Err(io::Error::new(io::ErrorKind::InvalidData, "réponse inattendue").into()),
    }
}

fn lire_texte(flux: &mut impl Read) -> io::Result<String> {
    let mut longueur = [0; 4];
    flux.read_exact(&mut longueur)?;
    let longueur = std::str::from_utf8(&longueur)
        .ok()
        .and_then(|t| usize::from_str_radix(t, 16).ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "longueur illisible"))?;
    let mut texte = vec![0; longueur];
    flux.read_exact(&mut texte)?;
    Ok(String::from_utf8_lossy(&texte).into_owned())
}

/// Une ligne de `adb devices -l` : `série   état  usb:1-1 product:x model:y device:z transport_id:3`.
fn lire_appareil(ligne: &str) -> Option<Appareil> {
    let (serie, reste) = ligne.split_once(char::is_whitespace)?;
    let reste = reste.trim();
    if serie.is_empty() || reste.is_empty() {
        return None;
    }
    let champ =
        |nom: &str| reste.split_whitespace().find_map(|m| m.strip_prefix(nom)?.strip_prefix(':'));
    // « no permissions (…) » contient des espaces.
    let etat = if reste.starts_with("no permissions") {
        "no permissions"
    } else {
        reste.split_whitespace().next()?
    };
    Some(Appareil {
        serie: serie.to_owned(),
        etat: etat.to_owned(),
        modele: champ("model").map(|m| m.replace('_', " ")),
        transport: champ("transport_id").and_then(|t| t.parse().ok()),
    })
}

/// Cherche `adb` : variable `FESTICAM_ADB`, à côté du programme, `PATH`, puis SDK Android.
fn chercher() -> Option<PathBuf> {
    let impose = env::var_os("FESTICAM_ADB").map(PathBuf::from);
    let voisins = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .into_iter()
        .flat_map(|d| [d.join(PROGRAMME), d.join("adb").join(PROGRAMME)]);
    let chemin = env::var_os("PATH").unwrap_or_default();
    let dans_path: Vec<_> = env::split_paths(&chemin).map(|d| d.join(PROGRAMME)).collect();
    let sdk = ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
        .into_iter()
        .filter_map(env::var_os)
        .map(|d| PathBuf::from(d).join("platform-tools").join(PROGRAMME));
    impose.into_iter().chain(voisins).chain(dans_path).chain(sdk).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_les_lignes_d_adb() {
        let utilisable =
            "R58M12 \t  device usb:1-2 product:a model:SM_G930F device:h transport_id:7";
        assert_eq!(
            lire_appareil(utilisable),
            Some(Appareil {
                serie: "R58M12".into(),
                etat: "device".into(),
                modele: Some("SM G930F".into()),
                transport: Some(7),
            })
        );
        let refuse = lire_appareil("0123 unauthorized usb:1-3 transport_id:8").unwrap();
        assert_eq!((refuse.etat.as_str(), refuse.modele), ("unauthorized", None));
        let bloque = "0123 no permissions (missing udev rules? user is in the plugdev group); see \
                      [http://developer.android.com/tools/device.html] usb:1-3 transport_id:9";
        let bloque = lire_appareil(bloque).unwrap();
        assert_eq!((bloque.etat.as_str(), bloque.transport), ("no permissions", Some(9)));
        assert_eq!(lire_appareil(""), None);
    }
}
