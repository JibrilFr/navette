package io.github.jibrilfr.navette.platform

import android.app.PendingIntent
import android.content.ActivityNotFoundException
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import android.provider.Settings
import androidx.core.content.IntentCompat
import androidx.core.net.toUri
import io.github.jibrilfr.navette.BuildConfig
import io.github.jibrilfr.navette.NavetteApp
import io.github.jibrilfr.navette.attempt
import io.github.jibrilfr.navette.updates.UpdateDevice
import java.io.File

/** Installs the updates of this app, and nothing else. */
class ApkInstaller(
    private val context: Context,
) : UpdateDevice {
    private val file = File(context.cacheDir, "update.apk")
    override val path: String = file.path
    override val version = BuildConfig.VERSION_NAME
    override val notices = UpdateNotifications(context)

    /** What Android wants to ask the person, while it could not be shown. */
    @Volatile private var question: Intent? = null

    override fun isVisible() = isAppVisible()

    override fun canInstall() = context.packageManager.canRequestPackageInstalls()

    override fun askToInstall() {
        val own = "package:${context.packageName}".toUri()
        try {
            open(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, own))
        } catch (_: ActivityNotFoundException) {
            open(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, own))
        }
    }

    override fun install() {
        val installer = context.packageManager.packageInstaller
        question = null
        // One that was never finished would keep its file.
        installer.mySessions.forEach { attempt { installer.abandonSession(it.sessionId) } }
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(context.packageName)
        params.setSize(file.length())
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            // The person has just asked for it in Navette. Android still asks them when it prefers to.
            params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
        }
        installer.openSession(installer.createSession(params)).use { session ->
            session.openWrite("navette.apk", 0, file.length()).use { output ->
                file.inputStream().use { it.copyTo(output) }
                session.fsync(output)
            }
            session.commit(answer().intentSender)
        }
    }

    /** Android writes its answer in this intent, which only opens [InstallReceiver]. */
    private fun answer(): PendingIntent {
        val intent = Intent(context, InstallReceiver::class.java)
        val mutable = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
        return PendingIntent.getBroadcast(context, 0, intent, mutable or PendingIntent.FLAG_UPDATE_CURRENT)
    }

    internal fun ask(intent: Intent) {
        question = intent
        if (isVisible()) showQuestion()
    }

    override fun showQuestion() {
        question?.let { open(it) }
    }

    /** The person answered, or Android gave up. */
    internal fun answered() {
        question = null
    }

    private fun open(intent: Intent) = context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))

    override fun erase() {
        file.delete()
    }
}

/** What Android says of the installation. When it works, this app is already replaced. */
class InstallReceiver : BroadcastReceiver() {
    override fun onReceive(
        context: Context,
        intent: Intent,
    ) {
        val session = (context.applicationContext as NavetteApp).session
        when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_SUCCESS -> {}

            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                IntentCompat
                    .getParcelableExtra(intent, Intent.EXTRA_INTENT, Intent::class.java)
                    ?.let(session.installer::ask)
            }

            else -> {
                val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, 0)
                session.installer.answered()
                session.updates.installation.refused(isByPerson = status == PackageInstaller.STATUS_FAILURE_ABORTED)
            }
        }
    }
}
