package io.github.jibrilfr.navette.platform

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import io.github.jibrilfr.navette.core.ProtectedStorage
import io.github.jibrilfr.navette.core.StorageProblem
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.ProviderException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Keeps the secrets of the core. Each one is encrypted with its own key of the Android Keystore, which never leaves the
 * secure hardware: deleting that key really erases the secret, even if the file can still be read from the disk.
 */
class KeystoreStorage(
    context: Context,
) : ProtectedStorage {
    private val directory = File(context.noBackupFilesDir, "secrets").apply { mkdirs() }
    private val keys by lazy { KeyStore.getInstance(PROVIDER).apply { load(null) } }

    @Synchronized
    override fun read(name: String): ByteArray? =
        guard {
            val file = file(name)
            if (!file.exists()) return@guard null
            val stored = file.readBytes()
            val key = keys.getKey(alias(name), null) as SecretKey? ?: return@guard null
            val cipher = Cipher.getInstance(ALGORITHM)
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_BITS, stored, 0, NONCE_BYTES))
            cipher.doFinal(stored, NONCE_BYTES, stored.size - NONCE_BYTES)
        }

    @Synchronized
    override fun write(
        name: String,
        secret: ByteArray,
    ) {
        guard {
            val key = keys.getKey(alias(name), null) as SecretKey? ?: createKey(name)
            val cipher = Cipher.getInstance(ALGORITHM)
            cipher.init(Cipher.ENCRYPT_MODE, key)
            val temporary = File(directory, "$name.new")
            FileOutputStream(temporary).use { output ->
                output.write(cipher.iv)
                output.write(cipher.doFinal(secret))
                output.fd.sync()
            }
            if (!temporary.renameTo(file(name))) throw IOException("rename")
        }
        secret.fill(0)
    }

    @Synchronized
    override fun erase(name: String) {
        guard {
            keys.deleteEntry(alias(name))
            file(name).delete()
        }
    }

    /** Erases every secret, even those whose file is lost. */
    @Synchronized
    fun eraseAll() {
        guard {
            keys
                .aliases()
                .toList()
                .filter { it.startsWith(PREFIX) }
                .forEach(keys::deleteEntry)
            directory.listFiles()?.forEach(File::delete)
        }
    }

    private fun file(name: String) = File(directory, name)

    private fun alias(name: String) = PREFIX + name

    private fun createKey(name: String): SecretKey {
        val purposes = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        val description =
            KeyGenParameterSpec
                .Builder(alias(name), purposes)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(KEY_BITS)
                .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER).run {
            init(description)
            generateKey()
        }
    }

    private fun <T> guard(action: () -> T): T =
        try {
            action()
        } catch (problem: GeneralSecurityException) {
            throw StorageProblem.Failed(problem::class.java.simpleName)
        } catch (problem: ProviderException) {
            throw StorageProblem.Failed(problem::class.java.simpleName)
        } catch (problem: IOException) {
            throw StorageProblem.Failed(problem::class.java.simpleName)
        }

    private companion object {
        const val PREFIX = "navette-"
        const val PROVIDER = "AndroidKeyStore"
        const val ALGORITHM = "AES/GCM/NoPadding"
        const val KEY_BITS = 256
        const val TAG_BITS = 128
        const val NONCE_BYTES = 12
    }
}
