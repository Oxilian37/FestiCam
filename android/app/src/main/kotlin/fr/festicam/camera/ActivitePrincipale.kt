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
import android.view.OrientationEventListener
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
    private lateinit var suiviInclinaison: OrientationEventListener
    private val serveur = Serveur(this)

    @Volatile
    private var etat = EtatMoteur()

    @Volatile
    private var connexion: Serveur.Connexion? = null

    @Volatile
    private var objectif = Objectif.ARRIERE

    @Volatile
    private var qualite = Qualite.HD
    private lateinit var objectifs: List<Objectif>
    private lateinit var boutonObjectif: Button
    private lateinit var boutonQualite: Button
    private var visible = false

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
        objectifs = moteur.objectifsPresents()
        val memoire = getPreferences(MODE_PRIVATE)
        objectif = Objectif.entries.find { it.code == memoire.getString(OBJECTIF, null) } ?: objectif
        qualite = Qualite.entries.find { it.code == memoire.getString(QUALITE, null) } ?: qualite
        if (objectif !in objectifs) objectifs.firstOrNull()?.let { objectif = it }
        boutonObjectif = findViewById(R.id.objectif)
        boutonQualite = findViewById(R.id.qualite)
        boutonObjectif.setOnClickListener {
            regler(objectifs.firstOrNull { it != objectif } ?: objectif, qualite)
        }
        boutonQualite.setOnClickListener { choisirQualite() }
        findViewById<SurfaceView>(R.id.apercu).holder.addCallback(this)
        suiviInclinaison = object : OrientationEventListener(this) {
            private var actuelle = 0
            override fun onOrientationChanged(degres: Int) {
                // Téléphone à plat : on garde la dernière position connue.
                if (degres == ORIENTATION_UNKNOWN) return
                val ecart = Math.floorMod(degres - actuelle + 180, 360) - 180
                // Marge de 60° au lieu de 45° pour ne pas hésiter entre deux positions.
                if (kotlin.math.abs(ecart) < 60) return
                actuelle = (degres + 45) / 90 % 4 * 90
                moteur.incliner(actuelle)
            }
        }
    }

    override fun onStart() {
        super.onStart()
        visible = true
        suiviInclinaison.enable()
        moteur.orienter(rotation())
        if (cameraAutorisee()) {
            moteur.ouvrir(objectif, qualite)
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
        suiviInclinaison.disable()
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
        moteur.orienter(rotation())
    }

    private fun rotation(): Int =
        (getSystemService(DISPLAY_SERVICE) as DisplayManager)
            .getDisplay(Display.DEFAULT_DISPLAY).rotation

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
    private fun regler(nouvelObjectif: Objectif, nouvelleQualite: Qualite) {
        if (nouvelObjectif in objectifs) objectif = nouvelObjectif
        qualite = nouvelleQualite
        getPreferences(MODE_PRIVATE).edit()
            .putString(OBJECTIF, objectif.code).putString(QUALITE, qualite.code).apply()
        if (visible && cameraAutorisee()) moteur.ouvrir(objectif, qualite)
        connexion?.envoyer(messageEtat())
        afficher()
    }

    private fun choisirQualite() {
        val menu = PopupMenu(this, boutonQualite)
        Qualite.entries.forEachIndexed { rang, choix ->
            menu.menu.add(1, rang, rang, choix.nom).isChecked = choix == qualite
        }
        menu.menu.setGroupCheckable(1, true, true)
        menu.setOnMenuItemClickListener {
            regler(objectif, Qualite.entries[it.itemId])
            true
        }
        menu.show()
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
        if (code == DEMANDE_CAMERA && visible && cameraAutorisee()) moteur.ouvrir(objectif, qualite)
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
        boutonObjectif.setText(objectif.nom)
        boutonObjectif.isEnabled = objectifs.size > 1
        boutonQualite.text = getString(R.string.qualite, getString(qualite.nom))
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
            !debogageActif() -> {
                proposer(R.string.ouvrir_reglages, ::ouvrirReglagesDebogage)
                getString(R.string.debogage_inactif)
            }
            else -> getString(R.string.attente)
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
        moteur.orienter(rotation())
        moteur.definirApercu(holder.surface, largeur, hauteur)
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) = moteur.retirerApercu()

    // --- Ordinateur ---

    private fun messageEtat(): ByteArray {
        val etat = etat
        val json = JSONObject()
            .put("objectif", objectif.code)
            .put("objectifs", JSONArray(objectifs.map { it.code }))
            .put("qualite", qualite.code)
            .put(
                "qualites",
                JSONArray(Qualite.entries.map { JSONObject().put("id", it.code).put("hauteur", it.hauteur) }),
            )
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
        regler(
            Objectif.entries.find { it.code == json.optString(OBJECTIF) } ?: objectif,
            Qualite.entries.find { it.code == json.optString(QUALITE) } ?: qualite,
        )
    }

    override fun demarrer(connexion: Serveur.Connexion) {
        moteur.diffuser(object : Destination {
            override fun format(codec: Int, largeur: Int, hauteur: Int, configuration: ByteArray) =
                connexion.nouveauFormat(Protocole.format(codec, largeur, hauteur, configuration))

            override fun image(
                horodatageUs: Long,
                cle: Boolean,
                quartsDeTour: Int,
                donnees: ByteBuffer,
            ) = connexion.envoyerImage(Protocole.image(horodatageUs, cle, quartsDeTour, donnees), cle)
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
        const val OBJECTIF = "objectif"
        const val QUALITE = "qualite"
    }
}
