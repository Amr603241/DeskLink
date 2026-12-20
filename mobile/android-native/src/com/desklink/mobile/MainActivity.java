package com.desklink.mobile;

import android.app.Activity;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.Window;
import android.view.WindowManager;
import android.webkit.JavascriptInterface;
import android.webkit.PermissionRequest;
import android.webkit.WebChromeClient;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Button;
import android.widget.FrameLayout;
import org.json.JSONObject;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.HttpURLConnection;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.NetworkInterface;
import java.net.Socket;
import java.net.URL;
import java.util.ArrayList;
import java.util.Enumeration;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicBoolean;

public class MainActivity extends Activity {
    private WebView webView;
    private boolean isLandscape = false;
    private volatile boolean running = true;
    private boolean pageLoaded = false;
    private final AtomicBoolean discoveryStarted = new AtomicBoolean(false);
    private final Handler mainHandler = new Handler(Looper.getMainLooper());

    private final BroadcastReceiver disconnectReceiver = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            if (SessionKeepAliveService.ACTION_DISCONNECT.equals(intent.getAction())) {
                mainHandler.post(() -> {
                    webView.evaluateJavascript("window.onNativeDisconnect && window.onNativeDisconnect();", null);
                    stopService(new Intent(MainActivity.this, SessionKeepAliveService.class));
                });
            }
        }
    };

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        requestWindowFeature(Window.FEATURE_NO_TITLE);

        if (Build.VERSION.SDK_INT >= 33 &&
                checkSelfPermission("android.permission.POST_NOTIFICATIONS") != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[]{"android.permission.POST_NOTIFICATIONS"}, 101);
        }

        IntentFilter filter = new IntentFilter(SessionKeepAliveService.ACTION_DISCONNECT);
        if (Build.VERSION.SDK_INT >= 33) {
            registerReceiver(disconnectReceiver, filter, Context.RECEIVER_NOT_EXPORTED);
        } else {
            registerReceiver(disconnectReceiver, filter);
        }

        FrameLayout root = new FrameLayout(this);
        root.setBackgroundColor(Color.parseColor("#F5F6F8"));

        webView = new WebView(this);
        WebSettings ws = webView.getSettings();
        ws.setJavaScriptEnabled(true);
        ws.setDomStorageEnabled(true);
        ws.setDatabaseEnabled(true);
        ws.setMediaPlaybackRequiresUserGesture(false);
        ws.setMixedContentMode(WebSettings.MIXED_CONTENT_COMPATIBILITY_MODE);
        ws.setAllowFileAccess(true);
        ws.setUseWideViewPort(true);
        ws.setLoadWithOverviewMode(true);
        ws.setBuiltInZoomControls(true);
        ws.setDisplayZoomControls(false);

        webView.addJavascriptInterface(new NativeBridge(), "DeskLinkNative");
        webView.setWebViewClient(new WebViewClient() {
            @Override
            public void onPageFinished(WebView view, String url) {
                pageLoaded = true;
                startLanDiscovery();
            }
        });
        webView.setWebChromeClient(new WebChromeClient() {
            @Override
            public void onPermissionRequest(PermissionRequest request) {
                request.grant(request.getResources());
            }
        });

        root.addView(webView, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));

        Button rotBtn = new Button(this);
        rotBtn.setText("⟳");
        rotBtn.setTextColor(Color.WHITE);
        rotBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        GradientDrawable bg = new GradientDrawable();
        bg.setColor(Color.parseColor("#AA1B1E27"));
        bg.setCornerRadius(dp(18));
        bg.setStroke(dp(1), Color.parseColor("#444B5C"));
        rotBtn.setBackground(bg);
        FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(dp(36), dp(36));
        lp.gravity = Gravity.BOTTOM | Gravity.START;
        lp.leftMargin = dp(12);
        lp.bottomMargin = dp(12);
        rotBtn.setLayoutParams(lp);
        rotBtn.setOnClickListener(v -> {
            isLandscape = !isLandscape;
            setRequestedOrientation(isLandscape
                    ? ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                    : ActivityInfo.SCREEN_ORIENTATION_PORTRAIT);
        });
        root.addView(rotBtn);

        setContentView(root);
        webView.loadUrl("file:///android_asset/index.html");
    }

    public class NativeBridge {
        @JavascriptInterface
        public void scanLan() {
            probeLanPort9000();
        }

        @JavascriptInterface
        public void setKeepScreenOn(final boolean on) {
            mainHandler.post(() -> {
                Intent svc = new Intent(MainActivity.this, SessionKeepAliveService.class);
                if (on) {
                    getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
                    if (Build.VERSION.SDK_INT >= 26) {
                        startForegroundService(svc);
                    } else {
                        startService(svc);
                    }
                } else {
                    getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
                    stopService(svc);
                }
            });
        }

        @JavascriptInterface
        public void installApkUrl(final String apkUrl) {
            new Thread(() -> {
                try {
                    notifyUpdateStatus("جاري تنزيل التحديث...");
                    URL url = new URL(apkUrl);
                    HttpURLConnection conn = (HttpURLConnection) url.openConnection();
                    conn.setInstanceFollowRedirects(true);
                    conn.setConnectTimeout(15000);
                    conn.setReadTimeout(30000);
                    conn.connect();

                    File outDir = getExternalFilesDir(null);
                    if (outDir == null) outDir = getCacheDir();
                    File apkFile = new File(outDir, "DeskLink-update.apk");
                    long totalBytes = conn.getContentLengthLong();
                    long downloaded = 0;
                    long lastUiMs = 0;
                    try (InputStream in = conn.getInputStream();
                         FileOutputStream out = new FileOutputStream(apkFile)) {
                        byte[] buf = new byte[8192];
                        int len;
                        while ((len = in.read(buf)) != -1) {
                            out.write(buf, 0, len);
                            downloaded += len;
                            long now = System.currentTimeMillis();
                            if (now - lastUiMs >= 150) {
                                lastUiMs = now;
                                notifyUpdateProgress(downloaded, totalBytes);
                            }
                        }
                    }
                    notifyUpdateProgress(downloaded, totalBytes > 0 ? totalBytes : downloaded);
                    conn.disconnect();

                    mainHandler.post(() -> {
                        try {
                            if (Build.VERSION.SDK_INT >= 26 && !getPackageManager().canRequestPackageInstalls()) {
                                notifyUpdateStatus("يرجى السماح بتثبيت التطبيقات من هذا المصدر...");
                                Intent permIntent = new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                                        Uri.parse("package:" + getPackageName()));
                                permIntent.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                                startActivity(permIntent);
                                return;
                            }
                            Intent intent = new Intent(Intent.ACTION_VIEW);
                            intent.setDataAndType(UpdateFileProvider.UPDATE_URI,
                                    "application/vnd.android.package-archive");
                            intent.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK
                                    | Intent.FLAG_GRANT_READ_URI_PERMISSION);
                            startActivity(intent);
                            notifyUpdateStatus("تم فتح مثبت التحديث.");
                        } catch (Exception e) {
                            notifyUpdateStatus("تعذر فتح المثبت: " + e.getMessage());
                        }
                    });
                } catch (Exception e) {
                    notifyUpdateStatus("فشل تنزيل التحديث: " + e.getMessage());
                }
            }).start();
        }
    }

    private void notifyUpdateStatus(String msg) {
        final String js = "window.onNativeUpdateStatus && window.onNativeUpdateStatus(" + JSONObject.quote(msg) + ");";
        mainHandler.post(() -> webView.evaluateJavascript(js, null));
    }

    private void notifyUpdateProgress(long downloaded, long total) {
        int pct = total > 0 ? (int) Math.min(100, (downloaded * 100) / total) : -1;
        final String js = "window.onNativeUpdateProgress && window.onNativeUpdateProgress("
                + pct + "," + downloaded + "," + total + ");";
        mainHandler.post(() -> webView.evaluateJavascript(js, null));
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (pageLoaded) {
            mainHandler.post(() -> webView.evaluateJavascript("window.onNativeResume && window.onNativeResume();", null));
        }
    }

    private void startLanDiscovery() {
        if (!discoveryStarted.compareAndSet(false, true)) {
            probeLanPort9000();
            return;
        }
        new Thread(() -> {
            DatagramSocket sock = null;
            try {
                sock = new DatagramSocket(9001);
                sock.setReuseAddress(true);
                byte[] buf = new byte[1024];
                while (running) {
                    DatagramPacket pkt = new DatagramPacket(buf, buf.length);
                    sock.receive(pkt);
                    String jsonStr = new String(pkt.getData(), 0, pkt.getLength(), "UTF-8").trim();
                    String ip = pkt.getAddress().getHostAddress();
                    try {
                        JSONObject obj = new JSONObject(jsonStr);
                        String id = obj.optString("id", "");
                        String name = obj.optString("name", ip);
                        if (!id.isEmpty()) notifyPeerFound(id, name, ip);
                    } catch (Exception ignored) {}
                }
            } catch (Exception ignored) {
            } finally {
                if (sock != null) sock.close();
            }
        }).start();

        probeLanPort9000();
    }

    private void probeLanPort9000() {
        new Thread(() -> {
            List<String> localIps = getLocalIpv4List();
            if (localIps.isEmpty()) return;
            ExecutorService pool = Executors.newFixedThreadPool(32);
            for (String localIp : localIps) {
                int lastDot = localIp.lastIndexOf('.');
                if (lastDot <= 0) continue;
                final String prefix = localIp.substring(0, lastDot + 1);
                for (int i = 1; i <= 254; i++) {
                    final String host = prefix + i;
                    if (host.equals(localIp)) continue;
                    pool.submit(() -> {
                        try (Socket s = new Socket()) {
                            s.connect(new InetSocketAddress(host, 9000), 180);
                            notifyServerFound("ws://" + host + ":9000", host);
                        } catch (Exception ignored) {}
                    });
                }
            }
            pool.shutdown();
        }).start();
    }

    private List<String> getLocalIpv4List() {
        List<String> wlanIps = new ArrayList<>();
        List<String> otherIps = new ArrayList<>();
        try {
            Enumeration<NetworkInterface> ifaces = NetworkInterface.getNetworkInterfaces();
            while (ifaces.hasMoreElements()) {
                NetworkInterface iface = ifaces.nextElement();
                if (!iface.isUp() || iface.isLoopback()) continue;
                String name = iface.getName() != null ? iface.getName().toLowerCase() : "";
                Enumeration<InetAddress> addrs = iface.getInetAddresses();
                while (addrs.hasMoreElements()) {
                    InetAddress addr = addrs.nextElement();
                    if (addr instanceof Inet4Address && addr.isSiteLocalAddress()) {
                        if (name.startsWith("wlan") || name.startsWith("wifi")) {
                            wlanIps.add(addr.getHostAddress());
                        } else {
                            otherIps.add(addr.getHostAddress());
                        }
                    }
                }
            }
        } catch (Exception ignored) {}
        wlanIps.addAll(otherIps);
        return wlanIps;
    }

    private void notifyPeerFound(String id, String name, String ip) {
        final String js = "window.onNativePeerDiscovered && window.onNativePeerDiscovered("
                + JSONObject.quote(id) + "," + JSONObject.quote(name) + "," + JSONObject.quote(ip) + ");";
        mainHandler.post(() -> webView.evaluateJavascript(js, null));
    }

    private void notifyServerFound(String wsUrl, String ip) {
        final String js = "window.onNativeServerFound && window.onNativeServerFound("
                + JSONObject.quote(wsUrl) + "," + JSONObject.quote(ip) + ");";
        mainHandler.post(() -> webView.evaluateJavascript(js, null));
    }

    @Override
    protected void onDestroy() {
        running = false;
        try { unregisterReceiver(disconnectReceiver); } catch (Exception ignored) {}
        stopService(new Intent(this, SessionKeepAliveService.class));
        super.onDestroy();
    }

    @Override
    public void onBackPressed() {
        if (webView.canGoBack()) {
            webView.goBack();
        } else {
            moveTaskToBack(true);
        }
    }

    private int dp(int v) {
        return Math.round(v * getResources().getDisplayMetrics().density);
    }
}
