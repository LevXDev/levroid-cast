package com.levser.levroidcast

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioPlaybackCaptureConfiguration
import android.media.AudioRecord
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import androidx.core.app.NotificationCompat
import java.io.BufferedOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.util.concurrent.atomic.AtomicBoolean

class CastService : Service() {
    companion object {
        const val ACTION_START = "com.levser.levroidcast.START"
        const val ACTION_STOP = "com.levser.levroidcast.STOP"
        const val EXTRA_HOST = "host"
        const val EXTRA_PORT = "port"
        const val EXTRA_AUDIO = "audio"
        const val EXTRA_RESULT_CODE = "result_code"
        const val EXTRA_RESULT_DATA = "result_data"

        private const val CHANNEL_ID = "levroid_cast_channel"
        private const val NOTIF_ID = 27183

        @Volatile
        var isCasting: Boolean = false
            private set

        @Volatile
        var activeStatus: String = ""
            private set

        var onStateChange: ((Boolean, String) -> Unit)? = null
    }

    private val running = AtomicBoolean(false)
    private var workerThread: Thread? = null
    private var audioThread: Thread? = null
    private var projection: MediaProjection? = null
    private var virtualDisplay: VirtualDisplay? = null
    private var codec: MediaCodec? = null
    private var socket: Socket? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP -> {
                stopCasting()
                stopSelf()
                return START_NOT_STICKY
            }
            ACTION_START -> {
                val host = intent.getStringExtra(EXTRA_HOST) ?: return START_NOT_STICKY
                val port = intent.getIntExtra(EXTRA_PORT, LevroidProtocol.DEFAULT_PORT)
                val withAudio = intent.getBooleanExtra(EXTRA_AUDIO, true)
                val resultCode = intent.getIntExtra(EXTRA_RESULT_CODE, 0)
                @Suppress("DEPRECATION")
                val resultData = intent.getParcelableExtra<Intent>(EXTRA_RESULT_DATA) ?: return START_NOT_STICKY

                startForegroundNotif("Casting 1080p · 60 FPS to $host")
                startCasting(host, port, withAudio, resultCode, resultData)
            }
        }
        return START_NOT_STICKY
    }

    private fun startForegroundNotif(text: String) {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        val ch = NotificationChannel(CHANNEL_ID, "Levroid Cast", NotificationManager.IMPORTANCE_LOW)
        nm.createNotificationChannel(ch)

        val stopIntent = Intent(this, CastService::class.java).setAction(ACTION_STOP)
        val stopPi = PendingIntent.getService(
            this, 0, stopIntent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val openPi = PendingIntent.getActivity(
            this, 1, Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val notif: Notification = NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.mipmap.ic_launcher)
            .setContentTitle("Levroid Cast Active")
            .setContentText(text)
            .setOngoing(true)
            .setContentIntent(openPi)
            .addAction(android.R.drawable.ic_menu_close_clear_cancel, "Stop", stopPi)
            .build()

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
        } else {
            startForeground(NOTIF_ID, notif)
        }
    }

    private fun computeSize(): Pair<Int, Int> {
        val dm = resources.displayMetrics
        val rawW = dm.widthPixels.coerceAtLeast(360)
        val rawH = dm.heightPixels.coerceAtLeast(360)
        val maxDim = maxOf(rawW, rawH)
        val scale = if (maxDim > 1920) 1920.0 / maxDim else 1.0
        val w = (((rawW * scale).toInt() + 8) / 16) * 16
        val h = (((rawH * scale).toInt() + 8) / 16) * 16
        return Pair(w.coerceAtLeast(368), h.coerceAtLeast(368))
    }

    private fun startCasting(
        host: String,
        port: Int,
        withAudio: Boolean,
        resultCode: Int,
        resultData: Intent
    ) {
        stopCasting()
        running.set(true)
        isCasting = true
        notifyUi(true, "Connecting to $host:$port…")

        val mgr = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        val mp = mgr.getMediaProjection(resultCode, resultData) ?: run {
            notifyUi(false, "Screen capture permission denied")
            stopCasting()
            stopSelf()
            return
        }
        mp.registerCallback(
            object : MediaProjection.Callback() {
                override fun onStop() {
                    stopCasting()
                    stopSelf()
                }
            },
            Handler(Looper.getMainLooper())
        )
        projection = mp
        val (encW, encH) = computeSize()
        val dpi = resources.displayMetrics.densityDpi

        workerThread = Thread({
            try {
                val sock = Socket()
                sock.tcpNoDelay = true
                sock.connect(InetSocketAddress(host, port), 5000)
                socket = sock

                val out = DataOutputStream(BufferedOutputStream(sock.getOutputStream(), 256 * 1024))
                val inp = DataInputStream(sock.getInputStream())
                val deviceModel = "${Build.MANUFACTURER} ${Build.MODEL}".trim()
                LevroidProtocol.writeHello(out, encW, encH, 60, withAudio, deviceModel)
                LevroidProtocol.readAck(inp)

                notifyUi(true, "Live 1080p · 60 FPS → $host")

                val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, encW, encH).apply {
                    setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
                    setInteger(MediaFormat.KEY_BIT_RATE, 10_000_000) // 10 Mbps high quality
                    setInteger(MediaFormat.KEY_FRAME_RATE, 60)
                    setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                        setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                    }
                }
                val enc = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
                enc.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                val surface = enc.createInputSurface()
                enc.start()
                codec = enc

                virtualDisplay = mp.createVirtualDisplay(
                    "LevroidCastDisplay",
                    encW,
                    encH,
                    dpi,
                    DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
                    surface,
                    null,
                    null
                )

                if (withAudio) {
                    startAudioCapture(mp, out)
                }

                val info = MediaCodec.BufferInfo()
                while (running.get()) {
                    val idx = enc.dequeueOutputBuffer(info, 20_000)
                    if (idx >= 0) {
                        val buf = enc.getOutputBuffer(idx)
                        if (buf != null && info.size > 0) {
                            val bytes = ByteArray(info.size)
                            buf.position(info.offset)
                            buf.get(bytes)
                            var flags: Byte = 0
                            if ((info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0) {
                                flags = (flags.toInt() or LevroidProtocol.FLAG_CONFIG.toInt()).toByte()
                            }
                            if ((info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME) != 0) {
                                flags = (flags.toInt() or LevroidProtocol.FLAG_KEYFRAME.toInt()).toByte()
                            }
                            LevroidProtocol.writePacket(
                                out,
                                LevroidProtocol.KIND_VIDEO_H264,
                                flags,
                                info.presentationTimeUs,
                                bytes
                            )
                            out.flush()
                        }
                        enc.releaseOutputBuffer(idx, false)
                    }
                }
            } catch (e: Exception) {
                if (running.get()) {
                    notifyUi(false, "Disconnected: ${e.message ?: "connection closed"}")
                }
            } finally {
                stopCasting()
                stopSelf()
            }
        }, "levroid-h264-cast").apply { start() }
    }

    @Suppress("MissingPermission")
    private fun startAudioCapture(mp: MediaProjection, out: DataOutputStream) {
        audioThread = Thread({
            var recorder: AudioRecord? = null
            try {
                val cfg = AudioPlaybackCaptureConfiguration.Builder(mp)
                    .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
                    .addMatchingUsage(AudioAttributes.USAGE_GAME)
                    .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
                    .build()
                val fmt = AudioFormat.Builder()
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setSampleRate(48_000)
                    .setChannelMask(AudioFormat.CHANNEL_IN_STEREO)
                    .build()
                val minBuf = AudioRecord.getMinBufferSize(
                    48_000, AudioFormat.CHANNEL_IN_STEREO, AudioFormat.ENCODING_PCM_16BIT
                ).coerceAtLeast(3840)

                recorder = AudioRecord.Builder()
                    .setAudioFormat(fmt)
                    .setBufferSizeInBytes(minBuf * 2)
                    .setAudioPlaybackCaptureConfig(cfg)
                    .build()

                recorder.startRecording()
                val pcm = ByteArray(3840) // 20ms of 48kHz stereo 16-bit
                while (running.get()) {
                    val read = recorder.read(pcm, 0, pcm.size)
                    if (read > 0) {
                        LevroidProtocol.writePacket(
                            out,
                            LevroidProtocol.KIND_AUDIO_PCM,
                            0,
                            System.nanoTime() / 1000L,
                            pcm,
                            0,
                            read
                        )
                    }
                }
            } catch (_: Exception) {
                // Gracefully continue video-only if audio permission was declined
            } finally {
                try { recorder?.stop() } catch (_: Exception) {}
                try { recorder?.release() } catch (_: Exception) {}
            }
        }, "levroid-audio-cast").apply { start() }
    }

    private fun stopCasting() {
        val wasRunning = running.getAndSet(false)
        isCasting = false
        try { socket?.close() } catch (_: Exception) {}
        socket = null
        try { virtualDisplay?.release() } catch (_: Exception) {}
        virtualDisplay = null
        try { codec?.stop() } catch (_: Exception) {}
        try { codec?.release() } catch (_: Exception) {}
        codec = null
        try { projection?.stop() } catch (_: Exception) {}
        projection = null
        audioThread = null
        if (wasRunning) {
            notifyUi(false, "")
        }
    }

    private fun notifyUi(casting: Boolean, status: String) {
        activeStatus = status
        onStateChange?.invoke(casting, status)
    }

    override fun onDestroy() {
        stopCasting()
        super.onDestroy()
    }
}
