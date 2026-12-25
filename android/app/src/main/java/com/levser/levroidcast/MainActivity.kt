package com.levser.levroidcast

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.view.Gravity
import android.view.View
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import com.google.android.material.button.MaterialButton
import com.google.android.material.switchmaterial.SwitchMaterial
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions

class MainActivity : AppCompatActivity() {
    private lateinit var tvStatus: TextView
    private lateinit var tvSpecBadge: TextView
    private lateinit var tvDiscoveredTitle: TextView
    private lateinit var tvDiscoveredHint: TextView
    private lateinit var tvFooter: TextView
    private lateinit var hostListContainer: LinearLayout
    private lateinit var btnScanQr: MaterialButton
    private lateinit var etHostAddress: EditText
    private lateinit var swAudio: SwitchMaterial
    private lateinit var btnCast: MaterialButton
    private lateinit var btnLang: MaterialButton

    private var arabic = false
    private var pendingTarget: TargetEndpoint? = null
    private var discovery: LanDiscovery? = null

    private val qrLauncher = registerForActivityResult(ScanContract()) { result ->
        val raw = result.contents ?: return@registerForActivityResult
        val parsed = LevroidProtocol.parseQrUri(raw)
        if (parsed != null) {
            etHostAddress.setText("${parsed.host}:${parsed.port}")
            requestProjectionAndCast(parsed)
        } else {
            Toast.makeText(
                this,
                if (arabic) "رمز QR غير صالح" else "Invalid Levroid Cast QR code",
                Toast.LENGTH_SHORT
            ).show()
        }
    }

    private val projectionLauncher =
        registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { res ->
            val target = pendingTarget ?: return@registerForActivityResult
            if (res.resultCode == RESULT_OK && res.data != null) {
                val svc = Intent(this, CastService::class.java).apply {
                    action = CastService.ACTION_START
                    putExtra(CastService.EXTRA_HOST, target.host)
                    putExtra(CastService.EXTRA_PORT, target.port)
                    putExtra(CastService.EXTRA_AUDIO, swAudio.isChecked)
                    putExtra(CastService.EXTRA_RESULT_CODE, res.resultCode)
                    putExtra(CastService.EXTRA_RESULT_DATA, res.data)
                }
                ContextCompat.startForegroundService(this, svc)
                updateUiState(true, "")
            }
        }

    private val permLauncher =
        registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
            // Proceed regardless — video still works even if audio permission was skipped
            pendingTarget?.let { launchProjectionPicker() }
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.activity_main)

        tvStatus = findViewById(R.id.tvStatus)
        tvSpecBadge = findViewById(R.id.tvSpecBadge)
        tvDiscoveredTitle = findViewById(R.id.tvDiscoveredTitle)
        tvDiscoveredHint = findViewById(R.id.tvDiscoveredHint)
        tvFooter = findViewById(R.id.tvFooter)
        hostListContainer = findViewById(R.id.hostListContainer)
        btnScanQr = findViewById(R.id.btnScanQr)
        etHostAddress = findViewById(R.id.etHostAddress)
        swAudio = findViewById(R.id.swAudio)
        btnCast = findViewById(R.id.btnCast)
        btnLang = findViewById(R.id.btnLang)

        btnLang.setOnClickListener {
            arabic = !arabic
            applyLanguage()
        }

        btnScanQr.setOnClickListener {
            val opts = ScanOptions().apply {
                setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                setPrompt(if (arabic) "وجّه الكاميرا إلى رمز QR على شاشة الكمبيوتر" else "Scan QR code on Levroid Cast PC")
                setBeepEnabled(false)
                setOrientationLocked(true)
            }
            qrLauncher.launch(opts)
        }

        btnCast.setOnClickListener {
            if (CastService.isCasting) {
                startService(Intent(this, CastService::class.java).setAction(CastService.ACTION_STOP))
                updateUiState(false, "")
            } else {
                val target = LevroidProtocol.parseQrUri(etHostAddress.text.toString())
                if (target == null) {
                    Toast.makeText(
                        this,
                        if (arabic) "أدخل عنوان IP الخاص بالكمبيوتر أو امسح رمز QR" else "Enter PC IP:Port or scan QR first",
                        Toast.LENGTH_SHORT
                    ).show()
                } else {
                    requestProjectionAndCast(target)
                }
            }
        }

        CastService.onStateChange = { casting, status ->
            runOnUiThread { updateUiState(casting, status) }
        }

        applyLanguage()
        updateUiState(CastService.isCasting, CastService.activeStatus)
    }

    override fun onStart() {
        super.onStart()
        discovery = LanDiscovery { hosts ->
            runOnUiThread { renderDiscoveredHosts(hosts) }
        }.also { it.start() }
    }

    override fun onStop() {
        discovery?.stop()
        discovery = null
        super.onStop()
    }

    private fun renderDiscoveredHosts(hosts: List<TargetEndpoint>) {
        hostListContainer.removeAllViews()
        if (hosts.isEmpty()) {
            tvDiscoveredHint.visibility = View.VISIBLE
            return
        }
        tvDiscoveredHint.visibility = View.GONE
        for (h in hosts) {
            val btn = MaterialButton(this).apply {
                text = "${h.name}  ·  ${h.host}"
                setBackgroundColor(getColor(R.color.levroid_sub_card))
                setTextColor(getColor(R.color.levroid_emerald_text))
                gravity = Gravity.START or Gravity.CENTER_VERTICAL
                setOnClickListener {
                    etHostAddress.setText("${h.host}:${h.port}")
                    requestProjectionAndCast(h)
                }
            }
            val lp = LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { bottomMargin = 8 }
            hostListContainer.addView(btn, lp)
        }
    }

    private fun requestProjectionAndCast(target: TargetEndpoint) {
        pendingTarget = target
        val needed = mutableListOf<String>()
        if (swAudio.isChecked &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED
        ) {
            needed.add(Manifest.permission.RECORD_AUDIO)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            needed.add(Manifest.permission.POST_NOTIFICATIONS)
        }
        if (needed.isNotEmpty()) {
            permLauncher.launch(needed.toTypedArray())
        } else {
            launchProjectionPicker()
        }
    }

    private fun launchProjectionPicker() {
        val mgr = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        projectionLauncher.launch(mgr.createScreenCaptureIntent())
    }

    private fun applyLanguage() {
        window.decorView.layoutDirection = if (arabic) View.LAYOUT_DIRECTION_RTL else View.LAYOUT_DIRECTION_LTR
        btnLang.text = if (arabic) "EN" else "العربية"
        tvSpecBadge.text = if (arabic) "1080p · 60 إطار/ث · بث Wi-Fi فوري" else "1080p · 60 FPS · Wi-Fi Screen Mirroring"
        tvDiscoveredTitle.text = if (arabic) "أجهزة الكمبيوتر على نفس الشبكة" else "Windows PCs on your Wi-Fi"
        tvDiscoveredHint.text = if (arabic) {
            "افتح Levroid Cast على الكمبيوتر ليظهر هنا تلقائياً"
        } else {
            "Open Levroid Cast on your PC to appear here automatically"
        }
        btnScanQr.text = if (arabic) "امسح رمز QR من الكمبيوتر" else "Scan QR Code on PC"
        etHostAddress.hint = if (arabic) "عنوان الكمبيوتر (مثال: 192.168.1.38:27183)" else "PC IP:Port (e.g. 192.168.1.38:27183)"
        swAudio.text = if (arabic) "بث صوت الهاتف (الألعاب والفيديو)" else "Stream Phone Audio (Games & Media)"
        tvFooter.text = if (arabic) "مجاني ومفتوح المصدر · بدون إعلانات · نفس شبكة Wi-Fi" else "100% Free & Open Source · Zero Ads · Same Wi-Fi Required"
        updateUiState(CastService.isCasting, CastService.activeStatus)
    }

    private fun updateUiState(casting: Boolean, status: String) {
        if (casting) {
            tvStatus.text = if (status.isNotBlank()) "● $status" else if (arabic) "● البث نشط الآن (1080p · 60 FPS)" else "● Casting Live (1080p · 60 FPS)"
            btnCast.text = if (arabic) "إيقاف البث" else "Stop Casting"
            btnCast.setBackgroundColor(getColor(R.color.levroid_red))
            btnCast.setTextColor(getColor(R.color.levroid_ink))
        } else {
            tvStatus.text = if (status.isNotBlank()) status else if (arabic) "● جاهز — اختر الكمبيوتر أو امسح رمز QR" else "● Ready — Tap your PC or scan QR code"
            btnCast.text = if (arabic) "بدء البث (1080p · 60 إطار/ث)" else "Start Casting (1080p · 60 FPS)"
            btnCast.setBackgroundColor(getColor(R.color.levroid_emerald))
            btnCast.setTextColor(0xFF041A12.toInt())
        }
    }
}
