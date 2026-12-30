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
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.view.Display
import android.view.KeyEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.WindowInsets
import android.view.WindowManager
import android.widget.Button
import android.widget.PopupMenu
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
    private val ui = Handler(Looper.getMainLooper())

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
    private lateinit var outilsPhoto: View
    private lateinit var aidePhoto: TextView
    private lateinit var boutonWebcam: Button
    private lateinit var boutonPhoto: Button
    private lateinit var boutonObjectif: Button
    private lateinit var boutonQualite: Button
    private lateinit var boutonRotation: Button
    private lateinit var boutonMiroir: Button
    private lateinit var boutonFlash: Button
    private lateinit var boutonRetardateur: Button
    private lateinit var boutonCamera: Button
    private lateinit var boutonDeclencheur: Button
    private lateinit var compteRebours: TextView
    private var modePhoto = false
    private var flashAllume = false
    private var retardateur = 0
    private var compte = 0
    private var photoEnCours = false
    private var visible = false

    /** Le téléphone retourné d'un demi-tour ne change pas sa configuration, seulement l'écran. */
    private val suiviEcran = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(ecran: Int) = Unit
        override fun onDisplayRemoved(ecran: Int) = Unit
        override fun onDisplayChanged(ecran: Int) {
            moteur.orienter(rotationEcran())
        }
    }

    private val ticRetardateur = object : Runnable {
        override fun run() {
            if (compte <= 0) {
                compteRebours.visibility = View.GONE
                capturerPhoto()
                return
            }
            compteRebours.text = compte.toString()
            compteRebours.visibility = View.VISIBLE
            compte--
            ui.postDelayed(this, 1000)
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
        photos.preparer()
        reglagesWebcam = findViewById(R.id.reglages_webcam)
        reglagesPhoto = findViewById(R.id.reglages_photo)
        outilsPhoto = findViewById(R.id.outils_photo)
        aidePhoto = findViewById(R.id.aide_photo)
        boutonWebcam = findViewById(R.id.mode_webcam)
        boutonPhoto = findViewById(R.id.mode_photo)
        boutonObjectif = findViewById(R.id.objectif)
        boutonQualite = findViewById(R.id.qualite)
        boutonRotation = findViewById(R.id.rotation)
        boutonMiroir = findViewById(R.id.miroir)
        boutonFlash = findViewById(R.id.flash)
        boutonRetardateur = findViewById(R.id.retardateur)
        boutonCamera = findViewById(R.id.changer_camera)
        boutonDeclencheur = findViewById(R.id.declencheur)
        compteRebours = findViewById(R.id.compte_rebours)
        boutonWebcam.setOnClickListener { choisirMode(false) }
        boutonPhoto.setOnClickListener { choisirMode(true) }
        boutonObjectif.setOnClickListener {
            possibles.keys.firstOrNull { it != reglages.objectif }
                ?.let { regler(pourObjectif(it, reglages.qualite)) }
        }
        boutonQualite.setOnClickListener { choisirQualite() }
        boutonRotation.setOnClickListener {
            regler(reglages.copy(rotation = (reglages.rotation + 90) % 360))
        }
        boutonMiroir.setOnClickListener { regler(reglages.copy(miroir = !reglages.miroir)) }
        boutonFlash.setOnClickListener { basculerFlash() }
        boutonRetardateur.setOnClickListener { basculerRetardateur() }
        boutonCamera.setOnClickListener {
            possibles.keys.firstOrNull { it != reglages.objectif }
                ?.let { regler(pourObjectif(it, reglages.qualite)) }
        }
        boutonDeclencheur.setOnClickListener { demanderPhoto() }
        findViewById<SurfaceView>(R.id.apercu).holder.addCallback(this)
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
        annulerRetardateur()
        ecrans().unregisterDisplayListener(suiviEcran)
        serveur.fermer()
        moteur.reglerTorche(false)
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

    override fun onKeyDown(code: Int, evenement: KeyEvent): Boolean {
        if (modePhoto && declencheurMateriel(code)) {
            if (evenement.repeatCount == 0) demanderPhoto()
            return true
        }
        return super.onKeyDown(code, evenement)
    }

    override fun onKeyUp(code: Int, evenement: KeyEvent): Boolean {
        if (modePhoto && declencheurMateriel(code)) return true
        return super.onKeyUp(code, evenement)
    }

    /** Boutons de volume, et déclencheurs Bluetooth qui envoient souvent les mêmes touches. */
    private fun declencheurMateriel(code: Int) = code in intArrayOf(
        KeyEvent.KEYCODE_VOLUME_UP,
        KeyEvent.KEYCODE_VOLUME_DOWN,
        KeyEvent.KEYCODE_CAMERA,
        KeyEvent.KEYCODE_HEADSETHOOK,
        KeyEvent.KEYCODE_MEDIA_PLAY,
        KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE,
        KeyEvent.KEYCODE_ENTER,
        KeyEvent.KEYCODE_DPAD_CENTER,
        KeyEvent.KEYCODE_FOCUS,
        KeyEvent.KEYCODE_SPACE,
    )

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
        if (!moteur.flashDisponible(reglages.objectif)) flashAllume = false
        moteur.reglerTorche(modePhoto && flashAllume)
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

    private fun choisirQualite() {
        val menu = PopupMenu(this, boutonQualite)
        possibles[reglages.objectif].orEmpty().forEach { choix ->
            menu.menu.add(1, choix.ordinal, choix.ordinal, choix.code).isChecked = choix == reglages.qualite
        }
        menu.menu.setGroupCheckable(1, true, true)
        menu.setOnMenuItemClickListener {
            regler(reglages.copy(qualite = Qualite.entries[it.itemId]))
            true
        }
        menu.show()
    }

    private fun choisirMode(photo: Boolean) {
        if (modePhoto == photo) return
        annulerRetardateur()
        modePhoto = photo
        if (photo) {
            demanderStockage()
            photos.preparer()
        }
        moteur.reglerTorche(modePhoto && flashAllume)
        afficher()
    }

    private fun basculerFlash() {
        if (!moteur.flashDisponible(reglages.objectif)) return
        flashAllume = !flashAllume
        moteur.reglerTorche(modePhoto && flashAllume)
        afficher()
    }

    private fun basculerRetardateur() {
        retardateur = when (retardateur) {
            0 -> 3
            3 -> 10
            else -> 0
        }
        afficher()
    }

    private fun demanderPhoto() {
        if (!modePhoto || photoEnCours) return
        if (compte > 0 || compteRebours.visibility == View.VISIBLE) {
            annulerRetardateur()
            afficher()
            return
        }
        if (retardateur > 0) {
            photoEnCours = true
            compte = retardateur
            ticRetardateur.run()
        } else {
            capturerPhoto()
        }
    }

    private fun capturerPhoto() {
        photoEnCours = true
        boutonDeclencheur.isEnabled = false
        moteur.prendrePhoto { jpeg ->
            val ok = jpeg != null && photos.enregistrer(jpeg, connexion != null)
            runOnUiThread {
                photoEnCours = false
                boutonDeclencheur.isEnabled = true
                if (!ok) texteEtat.setText(R.string.photo_impossible)
                else texteEtat.setText(R.string.photo_prise)
                afficher()
            }
        }
    }

    private fun annulerRetardateur() {
        ui.removeCallbacks(ticRetardateur)
        compte = 0
        photoEnCours = false
        compteRebours.visibility = View.GONE
        boutonDeclencheur.isEnabled = true
    }

    private fun demanderStockage() {
        if (Build.VERSION.SDK_INT in 23..28 &&
            checkSelfPermission(Manifest.permission.WRITE_EXTERNAL_STORAGE) != PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissions(arrayOf(Manifest.permission.WRITE_EXTERNAL_STORAGE), DEMANDE_STOCKAGE)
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
        if (code == DEMANDE_STOCKAGE) photos.preparer()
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
        boutonWebcam.isSelected = !modePhoto
        boutonPhoto.isSelected = modePhoto
        boutonWebcam.setBackgroundResource(R.drawable.segment)
        boutonPhoto.setBackgroundResource(R.drawable.segment)
        boutonWebcam.setTextColor(resources.getColor(R.color.texte))
        boutonPhoto.setTextColor(resources.getColor(R.color.texte))
        reglagesWebcam.visibility = if (modePhoto) View.GONE else View.VISIBLE
        reglagesPhoto.visibility = if (modePhoto) View.VISIBLE else View.GONE
        outilsPhoto.visibility = if (modePhoto) View.VISIBLE else View.GONE
        boutonObjectif.setText(reglages.objectif.nom)
        boutonObjectif.isEnabled = possibles.size > 1
        boutonQualite.text = getString(R.string.qualite, reglages.qualite.code)
        boutonRotation.text = getString(R.string.rotation, reglages.rotation)
        boutonMiroir.setText(if (reglages.miroir) R.string.miroir_actif else R.string.miroir_inactif)
        val flashOk = moteur.flashDisponible(reglages.objectif)
        boutonFlash.isEnabled = flashOk
        boutonFlash.setText(
            when {
                !flashOk -> R.string.flash_absent
                flashAllume -> R.string.flash_allume
                else -> R.string.flash_eteint
            },
        )
        boutonRetardateur.setText(
            when (retardateur) {
                3 -> R.string.retardateur_3
                10 -> R.string.retardateur_10
                else -> R.string.retardateur_non
            },
        )
        boutonCamera.isEnabled = possibles.size > 1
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
        if (relie || modePhoto) {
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
        const val OBJECTIF = "objectif"
        const val QUALITE = "qualite"
        const val ROTATION = "rotation"
        const val MIROIR = "miroir"
    }
}
