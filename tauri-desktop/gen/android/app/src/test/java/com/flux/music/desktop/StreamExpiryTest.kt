package com.flux.music.desktop

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class StreamExpiryTest {
    @Test fun eitherComponentCanExpire() {
        assertTrue(StreamExpiry.elapsed("v?expire=99", "", 100))
        assertTrue(StreamExpiry.elapsed("v?expire=101", "a?q=x&expire=100&n=1", 100))
        assertFalse(StreamExpiry.elapsed("v?expire=101", "a?expire=102", 100))
    }

    @Test fun ignoresUnrelatedFieldsAndLocalPaths() {
        for (url in listOf("/expire=1", "v?otherexpire=1", "v?expire=1x", "v#?expire=1")) {
            assertFalse(StreamExpiry.elapsed(url, "", 100))
        }
    }
}
