// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 微澜（Weilan / ZG Kernel）第一方代码
// 本文件：API 密钥的全局持久存储（SecretStore）——按 secret_ref 加密落盘，跨重启、跨游戏、跨会话有效。
// 口径：密钥只以「AndroidKeyStore 主密钥 + AES-256-GCM 密文」形式存在应用私有目录；不写日志、不进导出备份（导出备份由内核生成，不含此文件）。
// 依赖边界：仅 Android 平台栈（KeyStore / SharedPreferences）与 JDK，不引入第三方库。
package com.weilan.app

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.KeyStore
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** 全局密钥存储接口：按 `secret_ref` 保存真实密钥，直到用户主动更换或删除。 */
interface SecretStore {
    /** 读出全部已保存的密钥（secret_ref → 明文密钥）；无法解密的条目会被跳过。 */
    fun load(): Map<String, String>

    /** 保存或更换某个 `secret_ref` 对应的密钥。 */
    fun put(secretRef: String, value: String)

    /** 删除某个 `secret_ref` 对应的密钥。 */
    fun remove(secretRef: String)
}

/** 仅进程内存实现：JVM 单测与安全存储不可用时的降级。 */
class InMemorySecretStore(initial: Map<String, String> = emptyMap()) : SecretStore {
    private val map = LinkedHashMap<String, String>(initial)

    override fun load(): Map<String, String> = HashMap(map)

    override fun put(secretRef: String, value: String) {
        map[secretRef] = value
    }

    override fun remove(secretRef: String) {
        map.remove(secretRef)
    }
}

/**
 * Android 实现：AndroidKeyStore 生成 AES-256-GCM 主密钥（密钥材料不出 Keystore，无需用户单独授权），
 * 每次加密生成独立的 12 字节 IV，密文（IV + 密文/认证标签）以 Base64 存入应用私有 SharedPreferences。
 * `allowBackup=false`，因此不会随系统云备份离开设备；内核的整包导出备份同样不读取这里。
 */
class AndroidSecretStore(context: Context) : SecretStore {
    private val prefs = context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    override fun load(): Map<String, String> {
        val out = LinkedHashMap<String, String>()
        for ((ref, encoded) in prefs.all) {
            val value = (encoded as? String) ?: continue
            val plain = runCatching { decrypt(value) }.getOrNull() ?: continue
            out[ref] = plain
        }
        return out
    }

    override fun put(secretRef: String, value: String) {
        val cipherText = encrypt(value)
        // commit() 而非 apply()：密钥必须确认落盘成功才向界面回报「已保存」。
        val ok = prefs.edit().putString(secretRef, cipherText).commit()
        if (!ok) throw IllegalStateException("无法写入本机密钥存储")
    }

    override fun remove(secretRef: String) {
        prefs.edit().remove(secretRef).apply()
    }

    private fun secretKey(): SecretKey {
        val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        (keyStore.getEntry(KEY_ALIAS, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(KEY_ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    private fun encrypt(plain: String): String {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, secretKey())
        val iv = cipher.iv
        val cipherText = cipher.doFinal(plain.toByteArray(Charsets.UTF_8))
        return Base64.getEncoder().encodeToString(iv + cipherText)
    }

    private fun decrypt(encoded: String): String? {
        val raw = Base64.getDecoder().decode(encoded)
        if (raw.size <= IV_BYTES) return null
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.DECRYPT_MODE, secretKey(), GCMParameterSpec(128, raw, 0, IV_BYTES))
        val plain = cipher.doFinal(raw, IV_BYTES, raw.size - IV_BYTES)
        return String(plain, Charsets.UTF_8)
    }

    private companion object {
        const val ANDROID_KEYSTORE = "AndroidKeyStore"
        const val PREFS_NAME = "weilan_secrets"
        const val KEY_ALIAS = "weilan_secret_v1"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_BYTES = 12
    }
}