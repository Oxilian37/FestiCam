@file:Suppress("PLATFORM_CLASS_MAPPED_TO_KOTLIN")

package fr.festicam.camera

import android.net.LocalServerSocket
import android.net.LocalSocket
import android.os.Process
import android.os.SystemClock
import android.system.Os
import android.system.OsConstants
import android.util.Log
import org.json.JSONException
import org.json.JSONObject
import java.io.DataInputStream
import java.io.IOException
import java.util.ArrayDeque
import kotlin.concurrent.thread

/** Attend l'ordinateur sur la socket locale que `adb` sait joindre. Une connexion à la fois. */
class Serveur(private val ecouteur: Ecouteur) {
    interface Ecouteur {
        /** Messages à envoyer dès l'ouverture : présentation, puis état. */
        fun accueil(): List<ByteArray>
        fun connexionChangee(connexion: Connexion?)
        fun reglage(json: JSONObject)
        fun demarrer(connexion: Connexion)
        fun arreter()
        fun imageCle()
    }

    private val verrou = Any()
    private var ecoute: LocalServerSocket? = null
    private var active: Connexion? = null

    fun ouvrir() {
        synchronized(verrou) {
            if (ecoute != null) return
            val socket = try {
                LocalServerSocket(Protocole.ADRESSE)
            } catch (e: IOException) {
                Log.e(TAG, "écoute impossible", e)
                return
            }
            ecoute = socket
            thread(name = "accueil") { accueillir(socket) }
        }
    }

    fun fermer() {
        val (socket, connexion) = synchronized(verrou) {
            val couple = ecoute to active
            ecoute = null
            couple
        }
        connexion?.fermer()
        if (socket != null) {
            // close() seul ne réveille pas accept() sur toutes les versions d'Android.
            try {
                Os.shutdown(socket.fileDescriptor, OsConstants.SHUT_RDWR)
            } catch (_: Exception) {
            }
            try {
                socket.close()
            } catch (_: IOException) {
            }
        }
    }

    private fun accueillir(socket: LocalServerSocket) {
        while (synchronized(verrou) { ecoute === socket }) {
            val client = try {
                socket.accept()
            } catch (_: IOException) {
                if (synchronized(verrou) { ecoute === socket }) SystemClock.sleep(200)
                continue
            }
            if (!autorise(client)) {
                client.fermerSansErreur()
                continue
            }
            val connexion = Connexion(client)
            val libre = synchronized(verrou) {
                if (ecoute === socket && active == null) {
                    active = connexion
                    true
                } else {
                    false
                }
            }
            if (libre) connexion.lancer() else refuser(client)
        }
    }

    /** Une autre application du téléphone ne doit pas pouvoir lire la caméra par ce biais. */
    private fun autorise(client: LocalSocket): Boolean = try {
        client.peerCredentials.uid in intArrayOf(UID_ROOT, UID_SHELL, Process.myUid())
    } catch (_: IOException) {
        false
    }

    private fun refuser(client: LocalSocket) {
        thread(name = "refus") {
            try {
                client.outputStream.write(Protocole.ouverture())
                client.outputStream.write(Protocole.message(Protocole.REFUS, """{"raison":"occupe"}"""))
                client.outputStream.flush()
                client.shutdownOutput()
                SystemClock.sleep(300)
            } catch (_: IOException) {
            }
            client.fermerSansErreur()
        }
    }

    inner class Connexion(private val socket: LocalSocket) {
        private val file = ArrayDeque<ByteArray>()
        private var images = 0
        private var attendCle = true
        private var ouverte = true

        internal fun lancer() {
            envoyer(Protocole.ouverture())
            ecouteur.accueil().forEach(::envoyer)
            // Avant les fils : la fermeture ne peut donc pas être annoncée avant l'ouverture.
            ecouteur.connexionChangee(this)
            thread(name = "envoi") { ecrire() }
            thread(name = "reception") { lire() }
        }

        fun envoyer(message: ByteArray) {
            synchronized(file) {
                if (!ouverte) return
                file.add(message)
                (file as Object).notifyAll()
            }
        }

        /**
         * Met une image en attente. Si le câble ne suit pas, saute des images jusqu'à la prochaine
         * image clé plutôt que d'accumuler du retard. Renvoie faux quand une image clé est attendue.
         */
        fun envoyerImage(message: ByteArray, cle: Boolean): Boolean {
            synchronized(file) {
                if (!ouverte) return true
                if (images >= IMAGES_EN_ATTENTE) attendCle = true
                if (attendCle && (!cle || images >= IMAGES_EN_ATTENTE)) return false
                attendCle = false
                images++
                file.add(message)
                (file as Object).notifyAll()
                return true
            }
        }

        /** À appeler avant un nouveau `FORMAT` : la suite n'est lisible qu'à partir d'une image clé. */
        fun nouveauFormat(message: ByteArray) {
            synchronized(file) { attendCle = true }
            envoyer(message)
        }

        fun fermer() {
            synchronized(file) {
                if (!ouverte) return
                ouverte = false
                file.clear()
                (file as Object).notifyAll()
            }
            try {
                socket.shutdownInput()
            } catch (_: IOException) {
            }
            try {
                socket.shutdownOutput()
            } catch (_: IOException) {
            }
            socket.fermerSansErreur()
            // La place ne se libère qu'après l'annonce : la connexion suivante ne peut pas la doubler.
            ecouteur.connexionChangee(null)
            synchronized(verrou) { active = null }
        }

        private fun ecrire() {
            try {
                val sortie = socket.outputStream
                while (true) {
                    val message = synchronized(file) {
                        while (ouverte && file.isEmpty()) (file as Object).wait()
                        if (!ouverte) return
                        file.poll()!!.also { if (it[0].toInt() == Protocole.IMAGE) images-- }
                    }
                    sortie.write(message)
                }
            } catch (_: IOException) {
            } finally {
                fermer()
            }
        }

        private fun lire() {
            try {
                val entree = DataInputStream(socket.inputStream.buffered())
                val marque = ByteArray(Protocole.MARQUE.size)
                entree.readFully(marque)
                val version = entree.readUnsignedShort()
                if (!marque.contentEquals(Protocole.MARQUE) || version < 1) return
                while (true) {
                    val genre = entree.readUnsignedByte()
                    val taille = entree.readInt()
                    if (taille < 0 || taille > Protocole.TAILLE_MAX) return
                    val contenu = ByteArray(taille)
                    entree.readFully(contenu)
                    traiter(genre, contenu)
                }
            } catch (_: IOException) {
            } finally {
                fermer()
            }
        }

        private fun traiter(genre: Int, contenu: ByteArray) {
            when (genre) {
                Protocole.REGLER -> try {
                    ecouteur.reglage(JSONObject(String(contenu, Charsets.UTF_8)))
                } catch (_: JSONException) {
                }
                Protocole.DEMARRER -> ecouteur.demarrer(this)
                Protocole.ARRETER -> ecouteur.arreter()
                Protocole.IMAGE_CLE -> ecouteur.imageCle()
                Protocole.PING -> envoyer(
                    Protocole.message(
                        Protocole.PONG,
                        java.nio.ByteBuffer.allocate(contenu.size + 8)
                            .put(contenu).putLong(System.nanoTime() / 1000).array(),
                    ),
                )
            }
        }
    }

    private companion object {
        const val TAG = "FestiCam"
        const val UID_ROOT = 0
        const val UID_SHELL = 2000
        const val IMAGES_EN_ATTENTE = 6
    }
}

private fun LocalSocket.fermerSansErreur() {
    try {
        close()
    } catch (_: IOException) {
    }
}
