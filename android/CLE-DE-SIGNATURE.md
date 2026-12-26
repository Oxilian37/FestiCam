# Clé de signature de FestiCam Caméra

Android n'installe une nouvelle version par-dessus l'ancienne que si les deux sont signées avec la
même clé. Cette clé reste chez vous et dans les secrets GitHub du dépôt, jamais dans le code.

À faire une seule fois.

## 1. Créer la clé

**Windows** : ouvrir le menu Démarrer, taper `PowerShell`, ouvrir « Windows PowerShell », coller ce
bloc en entier puis appuyer sur Entrée.

```powershell
$rsa = New-Object System.Security.Cryptography.RSACng 3072
$demande = New-Object System.Security.Cryptography.X509Certificates.CertificateRequest "CN=FestiCam Camera", $rsa, ([System.Security.Cryptography.HashAlgorithmName]::SHA256), ([System.Security.Cryptography.RSASignaturePadding]::Pkcs1)
$certificat = $demande.CreateSelfSigned([DateTimeOffset]::Now.AddDays(-1), [DateTimeOffset]::Now.AddYears(50))
$cle = [Convert]::ToBase64String($certificat.Export("Pfx", "festicam"))
$fichier = Join-Path ([Environment]::GetFolderPath("MyDocuments")) "cle-festicam.txt"
Set-Content -Path $fichier -Value $cle -Encoding ASCII
Set-Clipboard -Value $cle
Write-Host "Cle copiee. Copie de secours : $fichier"
```

**Linux** : ouvrir un terminal et coller ce bloc.

```bash
cd "$(mktemp -d)"
openssl req -x509 -newkey rsa:3072 -nodes -days 18250 -subj "/CN=FestiCam Camera" -keyout cle.pem -out cert.pem
openssl pkcs12 -export -inkey cle.pem -in cert.pem -name festicam -passout pass:festicam | base64 -w0 > ~/cle-festicam.txt
rm cle.pem cert.pem
cat ~/cle-festicam.txt; echo
```

Sous Linux, copier la longue ligne affichée.

## 2. La donner à GitHub

1. Ouvrir <https://github.com/Oxilian37/FestiCam/settings/secrets/actions/new>.
2. Dans « Name », écrire `CLE_ANDROID`.
3. Dans « Secret », coller la clé.
4. Cliquer sur « Add secret ».

## 3. Garder la copie de secours

Le fichier `cle-festicam.txt` est dans Documents (Windows) ou dans le dossier personnel (Linux).
Rangez-le en lieu sûr, par exemple dans un gestionnaire de mots de passe. Ne l'envoyez à personne :
GitHub ne permet pas de relire un secret, et sans cette clé il faudrait désinstaller l'application
de chaque téléphone avant la mise à jour suivante.
