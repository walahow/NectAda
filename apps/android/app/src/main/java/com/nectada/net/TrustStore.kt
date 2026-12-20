package com.nectada.net

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Log
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.MapSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.Json
import java.nio.charset.StandardCharsets
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

@Serializable
data class TrustedPcRecord(
    val clientId: String,
    val hostName: String,
    val pskB64: String,
    val pairedAtMs: Long
)

/**
 * Hardware-backed Android Keystore (AES-256-GCM) encrypted storage for paired PC PSKs and
 * this Android device's persistent `device_id`. Stored in `MODE_PRIVATE` SharedPreferences
 * with `android:allowBackup="false"`.
 */
class AndroidTrustStore(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
    private val json = Json { ignoreUnknownKeys = true }
    private val mapSerializer = MapSerializer(String.serializer(), TrustedPcRecord.serializer())
    private val lock = Any()

    val deviceId: String
        get() = synchronized(lock) {
            val existing = prefs.getString(KEY_DEVICE_ID, null)
            if (!existing.isNullOrBlank()) {
                existing
            } else {
                val created = NectAdaCrypto.generateHexId()
                prefs.edit().putString(KEY_DEVICE_ID, created).apply()
                created
            }
        }

    fun getPsk(clientId: String): ByteArray? = synchronized(lock) {
        val record = loadMapLocked()[clientId] ?: return null
        return runCatching { NectAdaCrypto.b64Decode(record.pskB64) }
            .getOrNull()
            ?.takeIf { it.size == NectAdaCrypto.KEY_LEN }
    }

    fun saveTrustedPc(clientId: String, hostName: String, psk: ByteArray) = synchronized(lock) {
        require(psk.size == NectAdaCrypto.KEY_LEN)
        val map = loadMapLocked().toMutableMap()
        map[clientId] = TrustedPcRecord(
            clientId = clientId,
            hostName = hostName.take(64),
            pskB64 = NectAdaCrypto.b64Encode(psk),
            pairedAtMs = System.currentTimeMillis()
        )
        saveMapLocked(map)
    }

    fun clearAll(): Int = synchronized(lock) {
        val count = loadMapLocked().size
        prefs.edit().remove(KEY_TRUSTED_BLOB).apply()
        count
    }

    fun trustedCount(): Int = synchronized(lock) {
        loadMapLocked().size
    }

    private fun loadMapLocked(): Map<String, TrustedPcRecord> {
        val blob = prefs.getString(KEY_TRUSTED_BLOB, null) ?: return emptyMap()
        return try {
            val plain = decryptBlob(blob) ?: return emptyMap()
            json.decodeFromString(mapSerializer, plain)
        } catch (e: Exception) {
            Log.w(TAG, "Failed to read trusted PC store; resetting", e)
            emptyMap()
        }
    }

    private fun saveMapLocked(map: Map<String, TrustedPcRecord>) {
        val plain = json.encodeToString(mapSerializer, map)
        val encrypted = encryptBlob(plain)
        prefs.edit().putString(KEY_TRUSTED_BLOB, encrypted).apply()
    }

    private fun getOrCreateMasterKey(): SecretKey {
        val ks = KeyStore.getInstance(KEYSTORE_PROVIDER).apply { load(null) }
        (ks.getKey(KEY_ALIAS, null) as? SecretKey)?.let { return it }

        val keyGen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE_PROVIDER)
        val spec = KeyGenParameterSpec.Builder(
            KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        keyGen.init(spec)
        return keyGen.generateKey()
    }

    private fun encryptBlob(plaintext: String): String {
        val key = getOrCreateMasterKey()
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key)
        val iv = cipher.iv // 12 bytes
        val ct = cipher.doFinal(plaintext.toByteArray(StandardCharsets.UTF_8))
        val packed = ByteArray(1 + iv.size + ct.size)
        packed[0] = iv.size.toByte()
        System.arraycopy(iv, 0, packed, 1, iv.size)
        System.arraycopy(ct, 0, packed, 1 + iv.size, ct.size)
        return NectAdaCrypto.b64Encode(packed)
    }

    private fun decryptBlob(b64: String): String? {
        val packed = NectAdaCrypto.b64Decode(b64)
        if (packed.size < 2) return null
        val ivLen = packed[0].toInt() and 0xFF
        if (ivLen < 12 || packed.size <= 1 + ivLen + NectAdaCrypto.GCM_TAG_LEN) return null
        val iv = packed.copyOfRange(1, 1 + ivLen)
        val ct = packed.copyOfRange(1 + ivLen, packed.size)
        val key = getOrCreateMasterKey()
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, iv))
        val pt = cipher.doFinal(ct)
        return String(pt, StandardCharsets.UTF_8)
    }

    companion object {
        private const val TAG = "AndroidTrustStore"
        private const val PREFS_NAME = "nectada_trust_store"
        private const val KEY_DEVICE_ID = "device_id"
        private const val KEY_TRUSTED_BLOB = "trusted_pcs_enc_v1"
        private const val KEYSTORE_PROVIDER = "AndroidKeyStore"
        private const val KEY_ALIAS = "nectada_trust_master_aes256"
    }
}
