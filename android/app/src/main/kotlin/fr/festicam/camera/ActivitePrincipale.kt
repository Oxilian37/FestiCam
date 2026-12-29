package fr.festicam.camera

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.drawable.GradientDrawable
import android.hardware.display.DisplayManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.view.Display
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.WindowInsets
import android.view.WindowManager
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import org.json.JSONArray
import org.json.JSONObject
import java.nio.ByteBuffer

/** Seul écran de l'application. La caméra et l'écoute ne vivent que tant qu'il est visible. */
class ActivitePrincipale : Activity(), SurfaceHolder.Callback, Serveur.Ecouteur {
    private lateinit var moteur: Moteur
    private lateinit var texteEtat: TextView
    private lateinit var temoin: View
    private lateinit var action: Button
    private val serveur = Serveur(this)

    @Volatile
    private var etat = EtatMoteur()

    @Volatile
    private var connexion: Serveur.Connexion? = null

    @Volatile
    private var reglages = Reglages()

    /** Objectifs présents, et qualités possibles de chacun. */
    private lateinit var possibles: Map<Objectif, List<Qualite>>
    private lateinit var photos: Photos
    private lateinit var reglagesWebcam: View
    private lateinit var reglagesPhoto: View
    private lateinit var dossierPhoto: TextView
    private lateinit var aidePhoto: TextView
    private lateinit var boutonWebcam: Button
    private lateinit var boutonPhoto: Button
    private var modePhoto = false
    private var visible = false

    /** Le téléphone retourné d'un demi-tour ne change pas sa configuration, seulement l'écran. */
    private val suiviEcran = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(ecran: Int) = Unit
        override fun onDisplayRemoved(ecran: Int) = Unit
        override fun onDisplayChanged(ecran: Int) {
            moteur.orienter(rotationEcran())
        }
    }

    override fun onCreate(sauvegarde: Bundle?) {
        super.onCreate(sauvegarde)
        setContentView(R.layout.principale)
        texteEtat = findViewById(R.id.etat)
        temoin = findViewById(R.id.temoin)
        action = findViewById(R.id.action)
        respecterLesBarres(findViewById(R.id.panneau))

        moteur = Moteur(this) { nouveau ->
            etat = nouveau
            connexion?.envoyer(messageEtat())
            runOnUiThread(::afficher)
        }
        possibles = moteur.objectifsPresents().associateWith(moteur::qualitesPossibles)
        val memoire = getPreferences(MODE_PRIVATE)
        reglages = tenable(
            pourObjectif(
                Objectif.entries.find { it.code == memoire.getString(OBJECTIF, null) } ?: Objectif.ARRIERE,
                Qualite.entries.find { it.code == memoire.getString(QUALITE, null) } ?: Qualite.P720,
            ),
        )
        photos = Photos(this)
        photos.dossier().mkdirs()
        photos.ecrireCheminPourOrdinateur()
        reglagesWebcam = findViewById(R.id.reglages_webcam)
        reglagesPhoto = findViewById(R.id.reglages_photo)
        dossierPhoto = findViewById(R.id.dossier_photo)
        aidePhoto = findViewById(R.id.aide_photo)
        boutonWebcam = findViewById(R.id.mode_webcam)
        boutonPhoto = findViewById(R.id.mode_photo)
        boutonWebcam.setOnClickListener { choisirMode(false) }
        boutonPhoto.setOnClickListener { choisirMode(true) }
        findViewById<Button>(R.id.declencheur).setOnClickListener { prendrePhoto() }
        findViewById<Button>(R.id.choisir_dossier).setOnClickListener { choisirDossierPhoto() }
        findViewById<SurfaceView>(R.id.apercu).holder.addCallback(this)
        demanderStockage()
    }

    override fun onStart() {
        super.onStart()
        visible = true
        ecrans().registerDisplayListener(suiviEcran, null)
        moteur.orienter(rotationEcran())
        if (cameraAutorisee()) {
            moteur.ouvrir(reglages)
        } else {
            requestPermissionsSiPossible()
        }
        serveur.ouvrir()
        afficher()
    }

    override fun onResume() {
        super.onResume()
        // Retour des réglages d'Android : le débogage USB a pu changer.
        afficher()
    }

    override fun onStop() {
        visible = false
        ecrans().unregisterDisplayListener(suiviEcran)
        serveur.fermer()
        moteur.diffuser(null)
        moteur.fermer()
        super.onStop()
    }

    override fun onDestroy() {
        moteur.liberer()
        super.onDestroy()
    }

    override fun onConfigurationChanged(configuration: Configuration) {
        super.onConfigurationChanged(configuration)
        moteur.orienter(rotationEcran())
    }

    private fun ecrans() = getSystemService(DISPLAY_SERVICE) as DisplayManager

    private fun rotationEcran(): Int = ecrans().getDisplay(Display.DEFAULT_DISPLAY).rotation

    private fun respecterLesBarres(panneau: View) {
        val marge = panneau.paddingLeft
        panneau.setOnApplyWindowInsetsListener { vue, insets ->
            if (Build.VERSION.SDK_INT >= 30) {
                val barres = insets.getInsets(
                    WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout(),
                )
                vue.setPadding(marge + barres.left, marge, marge + barres.right, marge + barres.bottom)
            }
            insets
        }
    }

    // --- Réglages ---

    /** Seul chemin pour changer un réglage, depuis l'écran comme depuis l'ordinateur. */
    private fun regler(nouveaux: Reglages) {
        reglages = tenable(nouveaux)
        getPreferences(MODE_PRIVATE).edit()
            .putString(OBJECTIF, reglages.objectif.code)
            .putString(QUALITE, reglages.qualite.code)
            .putInt(ROTATION + reglages.objectif.code, reglages.rotation)
            .putBoolean(MIROIR + reglages.objectif.code, reglages.miroir)
            .apply()
        if (visible && cameraAutorisee()) moteur.ouvrir(reglages)
        connexion?.envoyer(messageEtat())
        afficher()
    }

    /**
     * Rotation et miroir sont gardés pour chaque caméra : sur un téléphone fixé debout, l'avant et
     * l'arrière demandent des rotations opposées.
     */
    private fun pourObjectif(objectif: Objectif, qualite: Qualite): Reglages {
        val memoire = getPreferences(MODE_PRIVATE)
        return Reglages(
            objectif,
            qualite,
            memoire.getInt(ROTATION + objectif.code, 0),
            memoire.getBoolean(MIROIR + objectif.code, false),
        )
    }

    /** Remplace ce que ce téléphone ne sait pas faire. */
    private fun tenable(voulus: Reglages): Reglages {
        val premier = possibles.keys.firstOrNull() ?: return voulus
        val present = if (voulus.objectif in possibles) voulus else pourObjectif(premier, voulus.qualite)
        val permise = present.qualite in possibles.getValue(present.objectif)
        return if (permise) present else present.copy(qualite = Qualite.P720)
    }

    private fun choisirMode(photo: Boolean) {
        modePhoto = photo
        afficher()
    }

    private fun prendrePhoto() {
        moteur.prendrePhoto { jpeg ->
            val ok = jpeg != null && photos.enregistrer(jpeg, connexion != null)
            runOnUiThread {
                if (!ok) texteEtat.setText(R.string.photo_impossible)
                afficher()
            }
        }
    }

    private fun choisirDossierPhoto() {
        if (Build.VERSION.SDK_INT >= 21) {
            startActivityForResult(Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), DEMANDE_DOSSIER)
        }
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == DEMANDE_DOSSIER && resultCode == RESULT_OK) {
            photos.choisir(data?.data)
            afficher()
        }
    }

    private fun demanderStockage() {
        if (Build.VERSION.SDK_INT in 23..28 &&
            checkSelfPermission(Manifest.permission.WRITE_EXTERNAL_STORAGE) != PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissions(arrayOf(Manifest.permission.WRITE_EXTERNAL_STORAGE), DEMANDE_STOCKAGE)
        }
    }

    private fun remplirChoix() {
        remplir(
            findViewById(R.id.objectif_choix),
            possibles.keys.map { it to getString(if (it == Objectif.ARRIERE) R.string.camera_arriere_court else R.string.camera_avant_court) },
            reglages.objectif,
        ) { regler(pourObjectif(it, reglages.qualite)) }
        remplir(
            findViewById(R.id.qualite_choix),
            possibles[reglages.objectif].orEmpty().map { it to it.code },
            reglages.qualite,
        ) { regler(reglages.copy(qualite = it)) }
        remplir(
            findViewById(R.id.rotation_choix),
            listOf(0, 90, 180, 270).map { it to "$it°" },
            reglages.rotation,
        ) { regler(reglages.copy(rotation = it)) }
        remplir(
            findViewById(R.id.miroir_choix),
            listOf(false to getString(R.string.miroir_non), true to getString(R.string.miroir_oui)),
            reglages.miroir,
        ) { regler(reglages.copy(miroir = it)) }
    }

    private fun <T> remplir(
        rangee: LinearLayout,
        choix: List<Pair<T, String>>,
        actuel: T,
        choisir: (T) -> Unit,
    ) {
        rangee.removeAllViews()
        choix.forEach { (valeur, texte) ->
            val bouton = Button(this)
            bouton.layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
            bouton.text = texte
            bouton.isAllCaps = false
            bouton.setBackgroundResource(R.drawable.segment)
            bouton.isSelected = valeur == actuel
            bouton.setTextColor(resources.getColor(R.color.texte))
            bouton.setOnClickListener { choisir(valeur) }
            rangee.addView(bouton)
        }
    }

    // --- Permission ---

    private fun cameraAutorisee() = Build.VERSION.SDK_INT < 23 ||
        checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED

    private fun requestPermissionsSiPossible() {
        if (Build.VERSION.SDK_INT >= 23) {
            requestPermissions(arrayOf(Manifest.permission.CAMERA), DEMANDE_CAMERA)
        }
    }

    override fun onRequestPermissionsResult(code: Int, permissions: Array<String>, resultats: IntArray) {
        if (code == DEMANDE_CAMERA && visible && cameraAutorisee()) moteur.ouvrir(reglages)
        if (code == DEMANDE_STOCKAGE) photos.dossier().mkdirs()
        afficher()
    }

    private fun autoriserCamera() {
        if (Build.VERSION.SDK_INT >= 23 &&
            shouldShowRequestPermissionRationale(Manifest.permission.CAMERA)
        ) {
            requestPermissionsSiPossible()
        } else {
            lancer(
                Intent(
                    Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                    Uri.fromParts("package", packageName, null),
                ),
            )
        }
    }

    // --- Affichage ---

    private fun debogageActif() =
        Settings.Global.getInt(contentResolver, Settings.Global.ADB_ENABLED, 0) == 1

    private fun ouvrirReglagesDebogage() {
        if (!lancer(Intent(Settings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS))) {
            lancer(Intent(Settings.ACTION_SETTINGS))
        }
    }

    private fun lancer(intention: Intent): Boolean = try {
        startActivity(intention)
        true
    } catch (_: ActivityNotFoundException) {
        false
    }

    private fun afficher() {
        val etat = etat
        val video = etat.video
        val relie = connexion != null
        var couleur = R.color.discret
        remplirChoix()
        boutonWebcam.isSelected = !modePhoto
        boutonPhoto.isSelected = modePhoto
        boutonWebcam.setBackgroundResource(R.drawable.segment)
        boutonPhoto.setBackgroundResource(R.drawable.segment)
        boutonWebcam.setTextColor(resources.getColor(R.color.texte))
        boutonPhoto.setTextColor(resources.getColor(R.color.texte))
        reglagesWebcam.visibility = if (modePhoto) View.GONE else View.VISIBLE
        reglagesPhoto.visibility = if (modePhoto) View.VISIBLE else View.GONE
        dossierPhoto.text = getString(R.string.dossier_personnel, photos.dossierAffiche())
        action.visibility = View.GONE
        texteEtat.text = when {
            !cameraAutorisee() -> {
                proposer(R.string.autoriser, ::autoriserCamera)
                getString(R.string.permission_refusee)
            }
            etat.erreur == ErreurCamera.OCCUPEE -> getString(R.string.camera_occupee)
            etat.erreur == ErreurCamera.ABSENTE -> getString(R.string.camera_absente)
            etat.erreur != null -> getString(R.string.camera_panne)
            video != null -> {
                couleur = R.color.direct
                getString(
                    if (video.reduite) R.string.en_direct_reduit else R.string.en_direct,
                    video.largeur, video.hauteur,
                )
            }
            relie -> {
                couleur = R.color.accent
                getString(R.string.connecte)
            }
            modePhoto && photos.enAttente() > 0 -> {
                couleur = R.color.hors_ligne
                aidePhoto.setText(R.string.aide_photo_hors_ligne)
                aidePhoto.setTextColor(resources.getColor(R.color.attente_photo))
                getString(R.string.photos_en_attente, photos.enAttente())
            }
            !debogageActif() -> {
                proposer(R.string.ouvrir_reglages, ::ouvrirReglagesDebogage)
                getString(R.string.debogage_inactif)
            }
            else -> getString(R.string.attente)
        }
        if (modePhoto && relie) {
            aidePhoto.setText(R.string.aide_photo)
            aidePhoto.setTextColor(resources.getColor(R.color.discret))
        } else if (modePhoto && photos.enAttente() == 0) {
            aidePhoto.setText(R.string.aide_photo)
            aidePhoto.setTextColor(resources.getColor(R.color.discret))
        }
        @Suppress("DEPRECATION")
        (temoin.background.mutate() as GradientDrawable).setColor(resources.getColor(couleur))
        // L'écran s'éteindrait en pleine diffusion et Android couperait la caméra.
        if (relie) {
            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        } else {
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }

    private fun proposer(texte: Int, geste: () -> Unit) {
        action.setText(texte)
        action.setOnClickListener { geste() }
        action.visibility = View.VISIBLE
    }

    // --- Aperçu ---

    override fun surfaceCreated(holder: SurfaceHolder) = Unit

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, largeur: Int, hauteur: Int) {
        moteur.orienter(rotationEcran())
        moteur.definirApercu(holder.surface, largeur, hauteur)
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) = moteur.retirerApercu()

    // --- Ordinateur ---

    private fun messageEtat(): ByteArray {
        val etat = etat
        val reglages = reglages
        val json = JSONObject()
            .put(OBJECTIF, reglages.objectif.code)
            .put("objectifs", JSONArray(possibles.keys.map { it.code }))
            .put(QUALITE, reglages.qualite.code)
            .put("qualites", JSONArray(possibles[reglages.objectif].orEmpty().map { it.code }))
            .put(ROTATION, reglages.rotation)
            .put(MIROIR, reglages.miroir)
            .put("camera", if (etat.erreur != null) "erreur" else if (etat.ouverte) "ouverte" else "fermee")
            .put("erreur", etat.erreur?.code ?: JSONObject.NULL)
            .put(
                "video",
                etat.video?.let {
                    JSONObject().put("largeur", it.largeur).put("hauteur", it.hauteur)
                        .put("codec", it.codec).put("reduite", it.reduite)
                } ?: JSONObject.NULL,
            )
        return Protocole.message(Protocole.ETAT, json.toString())
    }

    private fun messagePresentation(): ByteArray {
        val infos = packageManager.getPackageInfo(packageName, 0)
        val nom = if (Build.VERSION.SDK_INT >= 25) {
            Settings.Global.getString(contentResolver, Settings.Global.DEVICE_NAME)
        } else {
            null
        }
        val identifiant = Settings.Secure.getString(contentResolver, Settings.Secure.ANDROID_ID)
        val json = JSONObject()
            .put("nom", nom?.takeIf { it.isNotBlank() } ?: Build.MODEL)
            .put("fabricant", Build.MANUFACTURER)
            .put("modele", Build.MODEL)
            .put("android", Build.VERSION.SDK_INT)
            .put("application", infos.versionName)
            .put(
                "numero",
                if (Build.VERSION.SDK_INT >= 28) infos.longVersionCode.toInt()
                else @Suppress("DEPRECATION") infos.versionCode,
            )
            .put("identifiant", identifiant ?: "")
        return Protocole.message(Protocole.PRESENTATION, json.toString())
    }

    override fun accueil() = listOf(messagePresentation(), messageEtat())

    override fun connexionChangee(connexion: Serveur.Connexion?) {
        this.connexion = connexion
        if (connexion == null) moteur.diffuser(null)
        runOnUiThread(::afficher)
    }

    override fun reglage(json: JSONObject) = runOnUiThread {
        val objectif = Objectif.entries.find { it.code == json.optString(OBJECTIF) } ?: reglages.objectif
        val qualite = Qualite.entries.find { it.code == json.optString(QUALITE) } ?: reglages.qualite
        val base = pourObjectif(objectif, qualite)
        val rotation = json.optInt(ROTATION, base.rotation)
        regler(
            base.copy(
                rotation = if (rotation in listOf(0, 90, 180, 270)) rotation else base.rotation,
                miroir = json.optBoolean(MIROIR, base.miroir),
            ),
        )
    }

    override fun demarrer(connexion: Serveur.Connexion) {
        moteur.diffuser(object : Destination {
            override fun format(codec: Int, largeur: Int, hauteur: Int, configuration: ByteArray) =
                connexion.nouveauFormat(Protocole.format(codec, largeur, hauteur, configuration))

            override fun image(horodatageUs: Long, cle: Boolean, donnees: ByteBuffer) =
                connexion.envoyerImage(Protocole.image(horodatageUs, cle, donnees), cle)
        })
    }

    override fun arreter() {
        moteur.diffuser(null)
    }

    override fun imageCle() {
        moteur.demanderImageCle()
    }

    private companion object {
        const val DEMANDE_CAMERA = 1
        const val DEMANDE_STOCKAGE = 2
        const val DEMANDE_DOSSIER = 3
        const val OBJECTIF = "objectif"
        const val QUALITE = "qualite"
        const val ROTATION = "rotation"
        const val MIROIR = "miroir"
    }
}
