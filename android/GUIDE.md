# FestiCam Caméra : mettre un téléphone en service

Il faut un téléphone Android 5 ou plus récent, un câble USB qui transmet les données (certains
câbles ne font que charger) et l'ordinateur.

## 1. Activer le débogage USB

1. Sur le téléphone, ouvrir **Paramètres**, puis **À propos du téléphone**.
2. Toucher **7 fois** la ligne **Numéro de build**. Le téléphone indique que vous êtes développeur.
   Sur Samsung, cette ligne est dans « Informations sur le logiciel ». Sur Xiaomi, toucher
   « Version MIUI » ou « Version de l'OS ».
3. Revenir dans **Paramètres** et ouvrir **Options pour les développeurs** (parfois dans
   « Système » ou « Paramètres supplémentaires »).
4. Activer **Débogage USB**.

Quand vous ne vous servez plus du téléphone comme caméra, vous pouvez le désactiver au même endroit.

## 2. Installer l'application

1. Copier le fichier `.apk` sur le téléphone : brancher le câble, choisir **Transfert de fichiers**
   dans la notification USB, puis déposer le fichier dans le dossier **Download** depuis
   l'ordinateur.
2. Sur le téléphone, ouvrir l'application **Fichiers** (ou « Mes fichiers »), puis **Téléchargements**,
   et toucher le fichier.
3. Le téléphone demande d'autoriser l'installation :
   - Android 8 et suivants : toucher **Paramètres**, activer **Autoriser cette source**, revenir en
     arrière ;
   - Android 5 à 7 : dans **Paramètres**, **Sécurité**, activer **Sources inconnues**.
4. Toucher **Installer**. Si Play Protect affiche un avertissement, toucher **Plus de détails**, puis
   **Installer quand même** : l'application ne vient pas du Play Store, il ne la connaît donc pas.
5. Ouvrir **FestiCam Caméra** et autoriser l'appareil photo.

## Mise à jour

Quand le téléphone est branché et que FestiCam a une version plus récente, le bandeau affiche
« Faut le faire !!! ». L’installation n’est pas automatique : ouvrez « Webcam téléphone »,
acceptez la mise à jour, puis confirmez-la sur le téléphone. La nouvelle version s'installe
par-dessus l'ancienne.

Tant que la clé de signature définitive n'est pas en place, Android refuse cette mise à jour :
désinstallez d'abord l'application, puis réinstallez-la comme ci-dessus.

## 3. Brancher

1. Ouvrir **FestiCam Caméra** sur le téléphone et la laisser à l'écran.
2. Brancher le câble USB à l'ordinateur.
3. Le téléphone demande **Autoriser le débogage USB ?** Cocher **Toujours autoriser sur cet
   ordinateur**, puis toucher **Autoriser**.
4. Coucher le téléphone : l'image envoyée est toujours en largeur.
5. L'image arrive sur l'ordinateur. L'écran du téléphone reste allumé pendant ce temps.

## Régler l'image

Les réglages sont les mêmes sur le téléphone et sur l'ordinateur, et se suivent.

- **Caméra** : arrière ou avant.
- **Qualité** : 720p au départ. Le 1080p n'apparaît que si le téléphone le permet. Si le téléphone
  ne suit pas, il baisse la qualité tout seul et le dit.
- **Rotation** : tourne l'image de 0, 90, 180 ou 270°, par exemple si le téléphone est fixé debout.
  À 90° et 270°, l'image est recadrée pour rester en largeur, donc agrandie.
- **Miroir** : inverse la gauche et la droite.

Chaque caméra garde sa rotation et son miroir.

## Mode Photo

Le bouton **Photo** ouvre l’appareil photo. L’aperçu montre ce qui sera pris. Le gros bouton prend la photo. Les boutons de volume et un déclencheur Bluetooth font de même. Flash, retardateur et changement de caméra avant/arrière sont en haut à droite.

Les photos vont toujours dans le dossier **FestiCam** du téléphone (`Images/FestiCam`). Sur l’ordinateur, le Photomaton lit ce dossier tout seul.

## Si l'ordinateur ne voit pas le téléphone

- Essayer un autre câble, puis une autre prise USB, de préférence directement sur l'ordinateur.
- Débrancher, rebrancher, et regarder si la question du débogage s'affiche sur le téléphone.
- **Windows**, surtout avec un vieux téléphone : installer le pilote USB de la marque. Google en tient
  la liste : <https://developer.android.com/studio/run/oem-usb?hl=fr>.
- **Linux** : débrancher et rebrancher après l'installation du paquet ; au besoin, redémarrer.
- L'application doit rester ouverte à l'écran : Android coupe la caméra dès qu'on la quitte.
