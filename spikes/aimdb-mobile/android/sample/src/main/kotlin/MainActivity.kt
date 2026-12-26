package dev.aimdb.sample

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Bundle
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.lifecycle.lifecycleScope
import dev.aimdb.mobile.AimDbMobile
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import uniffi.aimdb_mobile.EventKind
import uniffi.aimdb_mobile.MobileConfig

/** Watches the charger while the activity exists. Try it with
 *  `adb shell cmd battery unplug` and `adb shell cmd battery reset`. */
class MainActivity : ComponentActivity() {
    private val changes = Channel<Pair<EventKind, Long>>(Channel.UNLIMITED)

    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            val kind = when (intent.action) {
                Intent.ACTION_POWER_DISCONNECTED -> EventKind.EXTERNAL_POWER_LOST
                Intent.ACTION_POWER_CONNECTED -> EventKind.EXTERNAL_POWER_RESTORED
                else -> return
            }
            changes.trySend(kind to System.currentTimeMillis())
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val log = TextView(this).also { setContentView(it) }
        registerReceiver(receiver, IntentFilter().apply {
            addAction(Intent.ACTION_POWER_CONNECTED)
            addAction(Intent.ACTION_POWER_DISCONNECTED)
        })
        lifecycleScope.launch {
            val db = AimDbMobile.open(
                MobileConfig(
                    // The emulator's name for the host machine.
                    brokerUrl = "mqtt://10.0.2.2:1883",
                    household = "emulator",
                    area = "4020",
                    outboxPath = filesDir.resolve("outbox.jsonl").path,
                    resendAfterMs = 5000u,
                ),
            )
            db.use {
                launch(start = CoroutineStart.UNDISPATCHED) {
                    db.events.collect { log.append("${it.kind} at ${it.observedAtMs}\n") }
                }
                launch { for ((kind, at) in changes) db.record(kind, at) }
                awaitCancellation()
            }
        }
    }

    override fun onDestroy() {
        unregisterReceiver(receiver)
        super.onDestroy()
    }
}
