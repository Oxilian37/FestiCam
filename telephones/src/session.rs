//! Conversation avec un téléphone branché, du branchement au débranchement.

use std::collections::VecDeque;
use std::io::{self, BufReader};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::adb::{Appareil, ErreurAdb};
use crate::decodeur::Decodeur;
use crate::protocole::{self, Codec, Envoi, Recu, Reglage};
use crate::{Canal, NonRelie, Partage, Situation, identite};

pub(crate) const PRESENCE: Duration = Duration::from_secs(2);
/// Sans un octet reçu pendant ce temps, malgré les `PING`, la liaison est perdue.
const SILENCE_MAX: Duration = Duration::from_secs(7);
const NOUVEL_ESSAI: Duration = Duration::from_millis(1000);
/// Au-delà, l'ordinateur ne suit pas : mieux vaut sauter des images que montrer du retard.
const FILE_MAX: usize = 12;

pub(crate) struct Session {
    pub appareil: Appareil,
    arret: AtomicBool,
    liaison: Mutex<Option<Liaison>>,
    origine: Instant,
}

struct Liaison {
    flux: TcpStream,
    video: bool,
}

impl Session {
    pub fn nouvelle(appareil: Appareil) -> Self {
        Self {
            appareil,
            arret: AtomicBool::new(false),
            liaison: Mutex::new(None),
            origine: Instant::now(),
        }
    }

    pub fn arreter(&self) {
        self.arret.store(true, Ordering::SeqCst);
        if let Some(liaison) = self.liaison.lock().unwrap().take() {
            let _ = liaison.flux.shutdown(Shutdown::Both);
        }
    }

    fn arretee(&self) -> bool {
        self.arret.load(Ordering::SeqCst)
    }

    fn maintenant_us(&self) -> u64 {
        self.origine.elapsed().as_micros() as u64
    }

    fn envoyer(&self, envoi: &Envoi) -> Result<(), NonRelie> {
        let mut place = self.liaison.lock().unwrap();
        let liaison = place.as_mut().ok_or(NonRelie)?;
        envoi.ecrire(&mut liaison.flux).map_err(|_| {
            // La lecture s'interrompt alors, et la session se relie de nouveau.
            let _ = liaison.flux.shutdown(Shutdown::Both);
            NonRelie
        })
    }

    pub fn regler(&self, reglage: Reglage) -> Result<(), NonRelie> {
        self.envoyer(&Envoi::Regler(reglage))
    }

    pub fn saluer(&self) {
        let _ = self.envoyer(&Envoi::Ping(self.maintenant_us()));
    }

    /// Demande ou coupe la vidéo, si ce n'est pas déjà fait.
    pub fn accorder(&self, regarde: bool) {
        let change = match self.liaison.lock().unwrap().as_mut() {
            Some(liaison) if liaison.video != regarde => {
                liaison.video = regarde;
                true
            }
            _ => false,
        };
        if change {
            let _ = self.envoyer(if regarde { &Envoi::Demarrer } else { &Envoi::Arreter });
        }
    }

    /// Se relie à l'application, encore et encore, jusqu'au débranchement.
    pub fn suivre(self: &Arc<Self>, partage: &Arc<Partage>) {
        while !self.arretee() {
            let situation = match partage.adb.ouvrir(&self.appareil, protocole::SOCKET) {
                Ok(flux) => self.converser(partage, flux).unwrap_or_else(|erreur| {
                    log::info!("{} : {erreur}", self.appareil.serie);
                    Situation::ApplicationFermee
                }),
                // L'application n'écoute pas : fermée, en arrière-plan ou pas installée.
                Err(ErreurAdb::Refus(_)) => Situation::ApplicationFermee,
                Err(erreur) => {
                    log::warn!("{} : {erreur}", self.appareil.serie);
                    Situation::HorsLigne
                }
            };
            *self.liaison.lock().unwrap() = None;
            if self.arretee() {
                break;
            }
            partage.modifier(self, |telephone| {
                partage.canal(&telephone.id).vider();
                telephone.situation = situation;
                telephone.etat = None;
            });
            thread::sleep(NOUVEL_ESSAI);
        }
    }

    /// Renvoie la situation du téléphone une fois la conversation finie.
    fn converser(
        self: &Arc<Self>,
        partage: &Arc<Partage>,
        mut flux: TcpStream,
    ) -> io::Result<Situation> {
        flux.set_read_timeout(Some(SILENCE_MAX))?;
        let mut lecture = BufReader::with_capacity(256 * 1024, flux.try_clone()?);
        if protocole::lire_ouverture(&mut lecture)? != protocole::VERSION {
            return Ok(Situation::Incompatible);
        }
        let presentation = match protocole::lire(&mut lecture)? {
            Recu::Presentation(presentation) => presentation,
            Recu::Refus { .. } => return Ok(Situation::Occupe),
            _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "présentation attendue")),
        };
        // Lire d'abord : écrire à un téléphone qui refuse et raccroche ferait perdre sa réponse.
        protocole::envoyer_ouverture(&mut flux)?;
        Envoi::Presentation {
            programme: "FestiCam".into(),
            version: env!("CARGO_PKG_VERSION").into(),
        }
        .ecrire(&mut flux)?;

        *self.liaison.lock().unwrap() = Some(Liaison { flux, video: false });
        if self.arretee() {
            self.arreter();
            return Ok(Situation::HorsLigne);
        }
        let id = identite(&self.appareil.serie, Some(&presentation.identifiant));
        partage.modifier(self, |telephone| {
            telephone.id.clone_from(&id);
            if !presentation.nom.is_empty() {
                telephone.nom.clone_from(&presentation.nom);
            }
            telephone.situation = Situation::Relie;
            if presentation.numero > 0 {
                telephone.version_application = Some(presentation.application.clone());
            }
            telephone.presentation = Some(presentation);
        });
        self.saluer();
        partage.verifier_version(self);
        partage.accorder(&id);

        let atelier = Arc::new(Atelier::default());
        let decodage = {
            let (atelier, partage, canal) = (atelier.clone(), partage.clone(), partage.canal(&id));
            let session = self.clone();
            thread::Builder::new()
                .name("decodage".into())
                .spawn(move || atelier.travailler(&session, &partage, &canal))?
        };
        let fin = self.ecouter(partage, &mut lecture, &atelier, &id);
        atelier.fermer();
        let _ = decodage.join();
        partage.canal(&id).vider();
        fin.map(|()| Situation::ApplicationFermee)
    }

    fn ecouter(
        self: &Arc<Self>,
        partage: &Arc<Partage>,
        lecture: &mut BufReader<TcpStream>,
        atelier: &Atelier,
        id: &str,
    ) -> io::Result<()> {
        let mut meilleur_trajet = u64::MAX;
        loop {
            match protocole::lire(lecture)? {
                Recu::Etat(etat) => {
                    if etat.video.is_none() {
                        partage.canal(id).vider();
                    }
                    partage.modifier(self, |telephone| telephone.etat = Some(etat));
                }
                Recu::Format { codec, configuration } => {
                    atelier.deposer(Tache::Format(codec, configuration));
                }
                Recu::Image { horodatage_us, cle, donnees } => {
                    let image = Tache::Image { horodatage_us, cle, donnees };
                    if atelier.deposer(image) {
                        let _ = self.envoyer(&Envoi::ImageCle);
                    }
                }
                Recu::Pong { envoye_us, telephone_us } => {
                    // Le trajet le plus court donne la comparaison d'horloges la plus juste.
                    let maintenant = self.maintenant_us();
                    let trajet = maintenant.saturating_sub(envoye_us);
                    if trajet <= meilleur_trajet {
                        meilleur_trajet = trajet;
                        let milieu = (envoye_us + trajet / 2) as i64;
                        atelier.regler_horloge(telephone_us as i64 - milieu);
                    }
                }
                Recu::Presentation(_) | Recu::Refus { .. } => {}
            }
        }
    }
}

enum Tache {
    Format(Codec, Vec<u8>),
    Image { horodatage_us: u64, cle: bool, donnees: Vec<u8> },
}

/// File entre la lecture et le décodage, pour que l'un ne freine pas l'autre.
#[derive(Default)]
struct Atelier {
    file: Mutex<File>,
    arrivee: Condvar,
}

#[derive(Default)]
struct File {
    taches: VecDeque<Tache>,
    fermee: bool,
    attend_cle: bool,
    /// Avance de l'horloge du téléphone sur la nôtre, en µs.
    ecart_us: Option<i64>,
}

impl Atelier {
    /// Renvoie vrai quand la file déborde et qu'il faut demander une image clé.
    fn deposer(&self, tache: Tache) -> bool {
        let mut file = self.file.lock().unwrap();
        let mut deborde = false;
        match &tache {
            Tache::Format(..) => file.attend_cle = false,
            Tache::Image { cle, .. } => {
                if *cle {
                    file.attend_cle = false;
                }
                if file.attend_cle {
                    return false;
                }
                if file.taches.len() >= FILE_MAX {
                    file.taches.retain(|t| matches!(t, Tache::Format(..)));
                    file.attend_cle = !*cle;
                    deborde = file.attend_cle;
                }
                if file.attend_cle {
                    return deborde;
                }
            }
        }
        file.taches.push_back(tache);
        self.arrivee.notify_one();
        deborde
    }

    fn regler_horloge(&self, ecart_us: i64) {
        self.file.lock().unwrap().ecart_us = Some(ecart_us);
    }

    fn fermer(&self) {
        self.file.lock().unwrap().fermee = true;
        self.arrivee.notify_one();
    }

    fn travailler(&self, session: &Session, partage: &Partage, canal: &Canal) {
        let mut decodeur = None;
        loop {
            let (tache, en_retard, ecart_us) = {
                let mut file = self
                    .arrivee
                    .wait_while(self.file.lock().unwrap(), |f| f.taches.is_empty() && !f.fermee)
                    .unwrap();
                if file.fermee {
                    return;
                }
                let tache = file.taches.pop_front().expect("file non vide");
                (tache, file.taches.iter().any(|t| matches!(t, Tache::Image { .. })), file.ecart_us)
            };
            match tache {
                Tache::Format(codec, configuration) => {
                    decodeur = match Decodeur::nouveau(codec, &configuration) {
                        Ok(nouveau) => Some(nouveau),
                        Err(erreur) => {
                            log::warn!("{erreur}");
                            None
                        }
                    };
                }
                Tache::Image { horodatage_us, donnees, .. } => {
                    let Some(decodeur) = decodeur.as_mut() else { continue };
                    // Une image déjà dépassée doit être décodée pour les suivantes, pas montrée.
                    match decodeur.decoder(&donnees, !en_retard) {
                        Ok(Some(pixels)) => {
                            let retard = ecart_us.map(|ecart| {
                                let capture = horodatage_us as i64 - ecart;
                                let retard = session.maintenant_us() as i64 - capture;
                                Duration::from_micros(retard.max(0) as u64)
                            });
                            canal.publier(pixels, retard);
                            partage.reveiller();
                        }
                        Ok(None) => {}
                        Err(erreur) => {
                            log::warn!("{erreur}");
                            let _ = session.envoyer(&Envoi::ImageCle);
                        }
                    }
                }
            }
        }
    }
}
