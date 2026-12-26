package dev.aimdb.mobile

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.withContext
import uniffi.aimdb_mobile.EventKind
import uniffi.aimdb_mobile.EventListener
import uniffi.aimdb_mobile.MobileConfig
import uniffi.aimdb_mobile.MobileNode
import uniffi.aimdb_mobile.PhoneEvent

/** What app code uses. No native handle leaves this class. */
class AimDbMobile private constructor(private val node: MobileNode) : AutoCloseable {

    /** Each collector gets its own subscription, starting with the next event. */
    val events: Flow<PhoneEvent> = callbackFlow {
        val subscription = node.subscribe(object : EventListener {
            override fun onEvent(event: PhoneEvent) {
                trySend(event)
            }

            override fun onClosed() {
                close()
            }
        })
        awaitClose {
            subscription.cancel()
            subscription.close()
        }
    }.buffer(Channel.UNLIMITED)

    /** Returns once the event is on disk. */
    suspend fun record(kind: EventKind, observedAtMs: Long): PhoneEvent =
        withContext(Dispatchers.IO) { node.record(kind, observedAtMs.toULong()) }

    suspend fun pending(): List<PhoneEvent> = withContext(Dispatchers.IO) { node.pending() }

    override fun close() {
        node.use { it.shutdown() }
    }

    companion object {
        suspend fun open(config: MobileConfig): AimDbMobile =
            withContext(Dispatchers.IO) { AimDbMobile(MobileNode.open(config)) }
    }
}
