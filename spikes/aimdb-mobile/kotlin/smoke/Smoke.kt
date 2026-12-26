import dev.aimdb.mobile.AimDbMobile
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import uniffi.aimdb_mobile.EventKind
import uniffi.aimdb_mobile.MobileConfig
import uniffi.aimdb_mobile.PhoneEvent
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.system.exitProcess

/** Usage: Smoke <observe|record|drain|live> <broker-url> <outbox-file> */
fun main(args: Array<String>): Unit = runBlocking {
    val (mode, url, outbox) = args
    val db = AimDbMobile.open(MobileConfig(url, "home-1", "4020", outbox, 1000u))

    suspend fun drained(ms: Long) = withTimeout(ms) {
        while (db.pending().isNotEmpty()) delay(50)
    }

    when (mode) {
        // Two changes arrive through the Flow, then nothing after cancelling.
        "observe" -> {
            val seen = CopyOnWriteArrayList<PhoneEvent>()
            val job = launch(start = CoroutineStart.UNDISPATCHED) { db.events.collect { seen += it } }
            delay(300)
            val a = db.record(EventKind.EXTERNAL_POWER_LOST, 1_000)
            val b = db.record(EventKind.EXTERNAL_POWER_RESTORED, 2_000)
            withTimeout(5_000) { while (seen.size < 2) delay(10) }
            job.cancelAndJoin()
            db.record(EventKind.EXTERNAL_POWER_LOST, 3_000)
            delay(500)
            check(seen == listOf(a, b)) { "expected two events, saw $seen" }
            drained(10_000)
            println("observe ok")
        }
        // Record, then die without any cleanup.
        "record" -> {
            val e = db.record(EventKind.EXTERNAL_POWER_LOST, 1_234_567)
            println("recorded ${e.eventId} ${e.observedAtMs}")
            Runtime.getRuntime().halt(0)
        }
        "drain" -> {
            println("restored ${db.pending().map { "${it.eventId} ${it.observedAtMs}" }}")
            drained(30_000)
            println("drain ok")
        }
        // The process stays alive while the script restarts the broker.
        "live" -> {
            db.record(EventKind.EXTERNAL_POWER_LOST, 10)
            drained(10_000)
            println("READY")
            readln()
            db.record(EventKind.EXTERNAL_POWER_RESTORED, 20)
            println("RECORDED")
            readln()
            drained(20_000)
            println("live ok")
        }
    }
    db.close()
    exitProcess(0)
}
