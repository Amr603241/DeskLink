import 'package:flutter/material.dart';
import 'package:webview_flutter/webview_flutter.dart';

void main() {
  WidgetsFlutterBinding.ensureInitialized();
  runApp(const DeskLinkMobileApp());
}

class DeskLinkMobileApp extends StatelessWidget {
  const DeskLinkMobileApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'DeskLink',
      debugShowCheckedModeBanner: false,
      theme: ThemeData.dark(useMaterial3: true).copyWith(
        colorScheme: ColorScheme.fromSeed(
          seedColor: const Color(0xFFEF443B),
          brightness: Brightness.dark,
        ),
      ),
      home: const DeskLinkHomeScreen(),
    );
  }
}

class DeskLinkHomeScreen extends StatefulWidget {
  const DeskLinkHomeScreen({super.key});

  @override
  State<DeskLinkHomeScreen> createState() => _DeskLinkHomeScreenState();
}

class _DeskLinkHomeScreenState extends State<DeskLinkHomeScreen> {
  final TextEditingController _serverCtrl = TextEditingController(
    text: 'http://192.168.1.10:9000',
  );
  WebViewController? _webCtrl;
  String? _activeUrl;

  void _openClient() {
    var raw = _serverCtrl.text.trim();
    if (raw.isEmpty) return;
    if (raw.startsWith('ws://')) raw = raw.replaceFirst('ws://', 'http://');
    if (raw.startsWith('wss://')) raw = raw.replaceFirst('wss://', 'https://');
    if (!raw.startsWith('http://') && !raw.startsWith('https://')) {
      raw = 'http://$raw';
    }
    final ctrl = WebViewController()
      ..setJavaScriptMode(JavaScriptMode.unrestricted)
      ..loadRequest(Uri.parse(raw));
    setState(() {
      _webCtrl = ctrl;
      _activeUrl = raw;
    });
  }

  @override
  Widget build(BuildContext context) {
    final isAr = Localizations.maybeLocaleOf(context)?.languageCode == 'ar' ||
        WidgetsBinding.instance.platformDispatcher.locale.languageCode == 'ar';

    if (_webCtrl != null && _activeUrl != null) {
      return Scaffold(
        appBar: AppBar(
          title: const Text('DeskLink'),
          actions: [
            IconButton(
              icon: const Icon(Icons.refresh),
              onPressed: () => _webCtrl?.reload(),
            ),
            IconButton(
              icon: const Icon(Icons.close),
              onPressed: () => setState(() {
                _webCtrl = null;
                _activeUrl = null;
              }),
            ),
          ],
        ),
        body: WebViewWidget(controller: _webCtrl!),
      );
    }

    return Directionality(
      textDirection: isAr ? TextDirection.rtl : TextDirection.ltr,
      child: Scaffold(
        appBar: AppBar(title: const Text('DeskLink Mobile')),
        body: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 420),
            child: Padding(
              padding: const EdgeInsets.all(20),
              child: Card(
                child: Padding(
                  padding: const EdgeInsets.all(20),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      Text(
                        isAr ? 'الاتصال بخادم DeskLink' : 'Connect to DeskLink Server',
                        style: const TextStyle(fontSize: 18, fontWeight: FontWeight.bold),
                      ),
                      const SizedBox(height: 12),
                      TextField(
                        controller: _serverCtrl,
                        decoration: InputDecoration(
                          labelText: isAr
                              ? 'عنوان السيرفر (LAN / Tailscale / VPS)'
                              : 'Server URL (LAN / Tailscale / VPS)',
                          hintText: 'http://192.168.1.10:9000',
                          border: const OutlineInputBorder(),
                        ),
                      ),
                      const SizedBox(height: 14),
                      FilledButton(
                        style: FilledButton.styleFrom(
                          backgroundColor: const Color(0xFFEF443B),
                          padding: const EdgeInsets.symmetric(vertical: 14),
                        ),
                        onPressed: _openClient,
                        child: Text(isAr ? 'فتح واجهة التحكم' : 'Open Remote Control'),
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}
