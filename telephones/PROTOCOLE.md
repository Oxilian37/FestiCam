# Protocole FestiCam Caméra, version 1

Conçu pour FestiCam. Le téléphone écoute, l'ordinateur se connecte à travers `adb`.

## Transport

L'application écoute sur la socket locale abstraite `festicam-camera` du téléphone. Elle n'ouvre
aucun port réseau et n'a pas la permission Internet. Elle n'accepte que les processus `shell` et
`root`, donc `adb`.

L'ordinateur parle au serveur `adb` (`127.0.0.1:5037`) : `host:transport-id:N`, puis
`localabstract:festicam-camera`. La même connexion TCP devient alors le tunnel vers l'application.
Aucun port local n'est réservé : plusieurs téléphones ne se gênent pas.

Une seule connexion à la fois par téléphone. Une deuxième reçoit `REFUS`.

## Trame

Tous les entiers sont gros-boutistes. À l'ouverture, chaque côté envoie 10 octets :
`FESTICAM` en ASCII, puis la version du protocole (`u16`). Ensuite, des messages :

| Champ | Type |
|---|---|
| genre | `u8` |
| longueur du contenu | `u32`, 8 Mio au plus |
| contenu | octets |

Le téléphone parle le premier : ouverture, puis `PRESENTATION` et `ETAT`, ou `REFUS`. L'ordinateur
n'écrit qu'après avoir lu `PRESENTATION`.

Un genre inconnu est ignoré. Un champ JSON inconnu est ignoré.

## Du téléphone vers l'ordinateur

| Genre | Nom | Contenu |
|---|---|---|
| 1 | `PRESENTATION` | JSON : `nom`, `fabricant`, `modele`, `android` (niveau d'API), `application` (version), `identifiant` (`ANDROID_ID`) |
| 2 | `ETAT` | JSON, voir plus bas. Envoyé à la connexion puis à chaque changement |
| 3 | `FORMAT` | `u8` codec (1 = H.264 Annexe B, 2 = JPEG), `u16` largeur, `u16` hauteur, puis SPS et PPS en H.264 |
| 4 | `IMAGE` | `u64` horodatage en µs (horloge du téléphone), `u8` drapeaux (bit 0 : image clé), `u8` quarts de tour horaires à appliquer, puis les données |
| 5 | `PONG` | les 8 octets du `PING`, puis `u64` horloge du téléphone en µs |
| 6 | `REFUS` | JSON : `raison` (`occupe`) ; la connexion est ensuite fermée |

`FORMAT` précède la première image, et chaque changement de taille ou de codec.

## De l'ordinateur vers le téléphone

| Genre | Nom | Contenu |
|---|---|---|
| 16 | `PRESENTATION` | JSON : `programme`, `version` |
| 17 | `REGLER` | JSON partiel : `objectif` et/ou `qualite` |
| 18 | `DEMARRER` | vide : envoyer la vidéo |
| 19 | `ARRETER` | vide : ne plus envoyer la vidéo |
| 20 | `IMAGE_CLE` | vide : demander une image clé |
| 21 | `PING` | `u64` libre |

## État

```json
{
  "objectif": "arriere",
  "objectifs": ["arriere", "avant"],
  "qualite": "hd",
  "qualites": [{"id": "hd", "hauteur": 720}],
  "camera": "ouverte",
  "erreur": null,
  "video": {"largeur": 1280, "hauteur": 720, "codec": "h264", "reduite": false}
}
```

- Le téléphone fait foi. Un réglage changé sur le téléphone ou par `REGLER` produit un `ETAT` :
  les deux côtés affichent donc toujours la même chose.
- `camera` : `ouverte`, `fermee` ou `erreur`. `erreur` : `permission`, `occupee`, `absente` ou `panne`.
- `video` vaut `null` hors diffusion. `reduite` indique que le téléphone n'a pas tenu la qualité demandée.
