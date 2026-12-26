# Téléphones comme caméras

Bibliothèque Rust `festicam-telephones` : trouve les téléphones branchés en USB, reçoit leur image,
change leurs réglages et se relie de nouveau toute seule. L'application du téléphone est dans
[`../android`](../android), le protocole dans [`PROTOCOLE.md`](PROTOCOLE.md).

## Utilisation

```rust
let reveil = Arc::new(move || contexte.request_repaint());
let (telephones, evenements) =
    Telephones::demarrer(Options { reveil: Some(reveil), ..Default::default() });

telephones.liste();                       // téléphones branchés : id, nom, situation, réglages
let flux = telephones.ouvrir("android:R58M12ABC"); // marche aussi si le téléphone est absent
flux.image();                             // dernière image RVBA, en largeur, ou None si absent
telephones.regler(id, Reglage { rotation: Some(Rotation::R90), ..Default::default() });
telephones.mettre_a_jour(id);             // ouvre l'écran d'installation sur le téléphone
```

- `Telephone::id` est l'identité matérielle à enregistrer dans un modèle.
- Le téléphone ne filme pour l'ordinateur que tant qu'un `Flux` existe.
- `Flux::image()` redevient `None` au débranchement, puis reprend seul au retour du même téléphone.
- `evenements` annonce `Branche`, `Change`, `Debranche` et `Adb`.
- `Telephone::mise_a_jour` est vrai quand l'APK livré est plus récent. `mettre_a_jour` envoie
  l'APK et ouvre l'écran d'installation : l'utilisateur confirme sur le téléphone.
- Aucun appel ne bloque, sauf `Flux::attendre`, qui a un délai, et `mettre_a_jour`, le temps
  d'envoyer l'APK. Dans une fenêtre, lancer `mettre_a_jour` hors du fil d'affichage.
- `Telephones`, `Flux` et `Reveil` se partagent entre fils : une fenêtre, par exemple une modale,
  peut garder `Telephones` et lire `liste()`, `ouvrir()`, `regler()` et `mettre_a_jour()`.

## adb

La bibliothèque parle au serveur `adb` déjà en marche, ou lance celui qu'elle trouve : variable
`FESTICAM_ADB`, dossier du programme, `PATH`, puis SDK Android. Elle n'arrête que le serveur qu'elle
a lancé.

| Système | Livraison |
|---|---|
| Windows | `adb.exe`, `AdbWinApi.dll` et `AdbWinUsbApi.dll` à côté du programme, version et empreinte fixées dans `emballage/windows/recuperer-adb.ps1`. L'installateur arrête `adb` avant de remplacer ou de supprimer ces fichiers. |
| Linux | Le paquet `.deb` dépend de `adb`, et de `android-sdk-platform-tools-common` pour les règles udev. Rien n'est copié. |
| macOS | `adb` du SDK Android ou de Homebrew. Rien n'est livré pour le moment. |

### Licences

- `adb` est sous licence Apache 2.0. La licence du SDK Android interdit de redistribuer le SDK
  (§3.4), sauf ses composants libres, qui suivent leur propre licence (§3.5). Seuls les trois fichiers
  ci-dessus sont donc livrés, avec `NOTICE.txt` dans `licences/adb-NOTICE.txt`.
- `adb` contient `libusb`, sous LGPL 2.1. Son code et celui d'`adb` sont publics :
  <https://android.googlesource.com/platform/packages/modules/adb> et
  <https://android.googlesource.com/platform/external/libusb>.
- OpenH264, le décodeur, est compilé dans le programme : licence BSD à 2 clauses, © Cisco Systems.
  Cisco ne couvre les brevets H.264 que pour ses propres binaires, pas pour cette compilation.

## Essais

- `cargo test` : faux serveur `adb` et faux téléphones, sur tous les systèmes.
- `cargo run --release --example essai-telephones` : fenêtre d'essai avec de vrais téléphones.
- `outils/essai-emulateurs.sh` : APK et récepteur sur un ou plusieurs émulateurs Android.
