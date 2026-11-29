package com.sharedash.app.server

import java.io.InputStream
import java.util.zip.DataFormatException
import java.util.zip.Inflater

internal const val MAX_DEFLATE_CHUNK = 4 * 1024 * 1024

/** Decode exactly one HTTP body without consuming the next keep-alive request. */
internal fun inflateChunk(
    stream: InputStream, wireLength: Int, originalLength: Int,
    output: ByteArray, consume: (Int) -> Unit
) {
    if (originalLength !in 1..MAX_DEFLATE_CHUNK || wireLength !in 1..originalLength)
        throw DataFormatException("Invalid compressed chunk length")
    val encoded = ByteArray(minOf(32 * 1024, wireLength))
    val inflater = Inflater()
    try {
        var remaining = wireLength
        var decoded = 0
        while (!inflater.finished()) {
            if (inflater.needsInput()) {
                if (remaining == 0) throw DataFormatException("Incomplete compressed chunk")
                val count = stream.read(encoded, 0, minOf(remaining, encoded.size))
                if (count <= 0) throw DataFormatException("Incomplete compressed chunk")
                inflater.setInput(encoded, 0, count)
                remaining -= count
            }
            val count = inflater.inflate(output)
            if (count > originalLength - decoded) throw DataFormatException("Decoded chunk exceeds its bounds")
            if (count > 0) {
                consume(count)
                decoded += count
            } else if (!inflater.finished() && !inflater.needsInput()) {
                throw DataFormatException("Invalid compressed chunk")
            }
        }
        if (decoded != originalLength || remaining != 0 || inflater.remaining != 0)
            throw DataFormatException("Encoded chunk length mismatch")
    } finally {
        inflater.end()
    }
}
