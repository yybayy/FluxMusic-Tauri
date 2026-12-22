package com.flux.music.desktop

internal object StreamExpiry {
    private val field = Regex("(?:^|&)expire=(\\d+)(?:&|$)")

    fun elapsed(url: String, audio: String, nowSeconds: Long): Boolean =
        sequenceOf(url, audio).any { stream ->
            val query = stream.substringBefore('#').substringAfter('?', "")
            val expiry = field.find(query)?.groupValues?.get(1)?.toLongOrNull()
            expiry != null && expiry <= nowSeconds
        }
}
