//! Touches choisies par l'utilisateur : raccourci de « Passage manuel » et touches des sources.

use egui::{Event, Key, Modifiers};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Raccourci {
    touche: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    ctrl: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    alt: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    maj: bool,
}

const CHIFFRES: [Key; 10] = [
    Key::Num0,
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
];

impl Raccourci {
    /// Raccourci correspondant à un appui. Une touche restée enfoncée ne compte qu'une fois.
    pub fn lire(evenement: &Event) -> Option<Self> {
        let Event::Key { key, physical_key, pressed: true, repeat: false, modifiers } = evenement
        else {
            return None;
        };
        // Sur un clavier français, la rangée des chiffres donne « & é " » sans Maj. On retient le
        // chiffre gravé sur la touche ; les autres touches suivent la disposition du clavier.
        let touche = physical_key.filter(|k| CHIFFRES.contains(k)).unwrap_or(*key);
        Some(Self::nouveau(touche, *modifiers))
    }

    pub fn nouveau(touche: Key, modificateurs: Modifiers) -> Self {
        Self {
            touche: touche.name().to_string(),
            ctrl: modificateurs.ctrl || modificateurs.command,
            alt: modificateurs.alt,
            maj: modificateurs.shift,
        }
    }

    /// Touches dont l'éditeur se sert déjà.
    pub fn reserve(&self) -> bool {
        let Some(touche) = Key::from_name(&self.touche) else { return true };
        if self.ctrl && !self.alt {
            return [Key::N, Key::O, Key::S, Key::A, Key::C, Key::V, Key::X, Key::Z, Key::Y]
                .contains(&touche);
        }
        [Key::Escape, Key::Space, Key::Delete, Key::Backspace, Key::Tab, Key::Enter]
            .contains(&touche)
    }

    pub fn nom(&self) -> String {
        let touche = match self.touche.as_str() {
            "Up" => "Flèche haut",
            "Down" => "Flèche bas",
            "Left" => "Flèche gauche",
            "Right" => "Flèche droite",
            "PageUp" => "Page haut",
            "PageDown" => "Page bas",
            "Home" => "Début",
            "End" => "Fin",
            autre => match Key::from_name(autre) {
                Some(touche) => touche.symbol_or_name(),
                None => autre,
            },
        };
        let modificateurs = [(self.ctrl, "Ctrl + "), (self.alt, "Alt + "), (self.maj, "Maj + ")];
        let debut: String =
            modificateurs.iter().filter(|(actif, _)| *actif).map(|(_, nom)| *nom).collect();
        debut + touche
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn appui(key: Key, physical_key: Option<Key>, modifiers: Modifiers, repeat: bool) -> Event {
        Event::Key { key, physical_key, pressed: true, repeat, modifiers }
    }

    #[test]
    fn clavier_francais() {
        let nom = |key, physique| {
            Raccourci::lire(&appui(key, Some(physique), Modifiers::NONE, false)).unwrap().nom()
        };
        assert_eq!(nom(Key::Quote, Key::Num4), "4");
        // La touche « M » d'un clavier français est à la place du point-virgule américain.
        assert_eq!(nom(Key::M, Key::Semicolon), "M");
        assert_eq!(nom(Key::A, Key::Q), "A");
        assert_eq!(nom(Key::ArrowUp, Key::ArrowUp), "Flèche haut");
    }

    #[test]
    fn une_touche_tenue_ne_compte_qu_une_fois() {
        assert_eq!(Raccourci::lire(&appui(Key::A, None, Modifiers::NONE, true)), None);
        assert!(Raccourci::lire(&appui(Key::A, None, Modifiers::NONE, false)).is_some());
    }

    #[test]
    fn touches_de_l_editeur_refusees() {
        let maj = Raccourci::nouveau(Key::M, Modifiers::CTRL | Modifiers::SHIFT);
        assert_eq!((maj.nom().as_str(), maj.reserve()), ("Ctrl + Maj + M", false));
        assert!(Raccourci::nouveau(Key::S, Modifiers::CTRL).reserve());
        assert!(Raccourci::nouveau(Key::Escape, Modifiers::NONE).reserve());
        assert!(!Raccourci::nouveau(Key::F5, Modifiers::NONE).reserve());
        let relu = serde_json::from_str(&serde_json::to_string(&maj).unwrap()).unwrap();
        assert_eq!(maj, relu);
    }
}
