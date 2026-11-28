package me.ogarcia.meshctl

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.location.Location
import android.location.LocationManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import androidx.core.content.ContextCompat
import androidx.core.location.LocationListenerCompat
import androidx.core.location.LocationManagerCompat
import androidx.core.location.LocationRequestCompat

/**
 * Where the phone is, as it moves, for radios to be told: asked of
 * Android's own location, by its fused provider where it has one, by the
 * GPS and the network otherwise, as precisely as it can, as a node's
 * position is to be; no more often than the daemon tells a radio, which
 * spaces it more still. Without leave to know it yet, it looks again now
 * and then, until it has it or is stopped.
 */
class PhoneLocation(private val context: Context, private val told: (Location) -> Unit) {
  private val manager = context.getSystemService(LocationManager::class.java)
  private val main = Handler(Looper.getMainLooper())
  private var on = false

  private val listener = LocationListenerCompat { told(it) }

  private val retry = Runnable { if (on) listen() }

  /** Whether the person let the app know where the phone is. */
  fun allowed(): Boolean = listOf(
    Manifest.permission.ACCESS_FINE_LOCATION,
    Manifest.permission.ACCESS_COARSE_LOCATION,
  ).any { ContextCompat.checkSelfPermission(context, it) == PackageManager.PERMISSION_GRANTED }

  /** Starts telling where the phone is, as it moves. */
  fun start() {
    on = true
    listen()
  }

  /** Stops it. */
  fun stop() {
    on = false
    main.removeCallbacks(retry)
    manager?.removeUpdates(listener)
  }

  private fun listen() {
    main.removeCallbacks(retry)
    val manager = manager ?: return
    if (!allowed()) {
      main.postDelayed(retry, RETRY_MS)
      return
    }
    manager.removeUpdates(listener)
    val providers =
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
        manager.hasProvider(LocationManager.FUSED_PROVIDER)
      ) {
        listOf(LocationManager.FUSED_PROVIDER)
      } else {
        listOf(LocationManager.GPS_PROVIDER, LocationManager.NETWORK_PROVIDER)
          .filter { manager.allProviders.contains(it) }
      }
    val request = LocationRequestCompat.Builder(EVERY_MS)
      .setMinUpdateDistanceMeters(MOVED_METRES)
      .setQuality(LocationRequestCompat.QUALITY_HIGH_ACCURACY)
      .build()
    try {
      for (provider in providers) {
        LocationManagerCompat.requestLocationUpdates(manager, provider, request, listener, Looper.getMainLooper())
      }
      // What it knows already, at once: the daemon tells it if it is fresh.
      providers.firstNotNullOfOrNull { manager.getLastKnownLocation(it) }?.let(told)
    } catch (error: SecurityException) {
      // Leave taken back meanwhile: asked again in a while.
      main.postDelayed(retry, RETRY_MS)
    }
  }

  private companion object {
    /** No more often than this, nor for less than this moved. */
    const val EVERY_MS = 30_000L
    const val MOVED_METRES = 25f

    /** How long to wait for leave before looking again. */
    const val RETRY_MS = 30_000L
  }
}
