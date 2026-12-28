package com.carriez.flutter_hbb

/**
 * Remotek: l'app si apre solo dopo impronta, PIN o sequenza del telefono, e lo
 * richiede dopo ATTESA_MS passati fuori dall'app. Finche' non e' sbloccata il
 * contenuto resta nascosto; senza un blocco schermo sul telefono si chiude.
 */

import android.app.Activity
import android.app.KeyguardManager
import android.content.Context
import android.os.Build
import android.os.SystemClock
import android.view.View
import android.widget.Toast

const val REQ_SBLOCCO = 301
private const val ATTESA_MS = 2 * 60 * 1000L

class Sblocco(private val activity: Activity) {
    private var sbloccata = false
    private var inAttesa = false
    private var uscita = 0L

    fun onCreate() {
        mostra(false)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            // Niente anteprima dello schermo del cliente fra le app recenti.
            activity.setRecentsScreenshotEnabled(false)
        }
    }

    fun onStart() {
        if (inAttesa) return
        if (sbloccata && SystemClock.elapsedRealtime() - uscita < ATTESA_MS) return
        sbloccata = false
        mostra(false)
        val keyguard = activity.getSystemService(Context.KEYGUARD_SERVICE) as KeyguardManager
        @Suppress("DEPRECATION")
        val richiesta = keyguard.createConfirmDeviceCredentialIntent(
            activity.getString(R.string.remotek_sblocco_titolo),
            activity.getString(R.string.remotek_sblocco_testo)
        )
        if (richiesta == null) {
            Toast.makeText(activity, R.string.remotek_sblocco_assente, Toast.LENGTH_LONG).show()
            activity.finish()
            return
        }
        inAttesa = true
        activity.startActivityForResult(richiesta, REQ_SBLOCCO)
    }

    fun onStop() {
        if (sbloccata) uscita = SystemClock.elapsedRealtime()
    }

    fun onResult(resultCode: Int) {
        inAttesa = false
        if (resultCode == Activity.RESULT_OK) {
            sbloccata = true
            uscita = SystemClock.elapsedRealtime()
            mostra(true)
        } else {
            activity.finish()
        }
    }

    private fun mostra(si: Boolean) {
        activity.findViewById<View>(android.R.id.content).visibility =
            if (si) View.VISIBLE else View.INVISIBLE
    }
}
