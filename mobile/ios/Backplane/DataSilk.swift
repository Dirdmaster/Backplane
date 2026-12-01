import SwiftUI
import WebKit

struct DataSilkTab: View {
    let client: DataClient
    let thread: String
    let path: String
    @Environment(\.colorScheme) private var scheme
    @Environment(\.scenePhase) private var phase
    @State private var failure = ""
    @State private var checkpoint = 0
    private var launch: (url: URL, token: String)? {
        guard let base = client.solidCraftHubBase(), var components = URLComponents(url: base.baseURL, resolvingAgainstBaseURL: false) else { return nil }
        components.path = "/overprint-pane/"
        components.queryItems = [URLQueryItem(name: "thread", value: thread), URLQueryItem(name: "path", value: path), URLQueryItem(name: "theme", value: scheme == .light ? "light" : "dark")]
        guard let url = components.url else { return nil }
        return (url, base.token)
    }
    var body: some View {
        Group {
            if let launch {
                SilkWKView(url: launch.url, token: launch.token, checkpoint: checkpoint, onError: { failure = $0 })
                    .id(thread + "|" + path + "|" + (scheme == .light ? "light" : "dark"))
            } else { Text(Tr.t("Not connected to the hub.")) }
        }
        .overlay(alignment: .bottom) { if !failure.isEmpty { Text(failure).font(.caption).padding(8).background(BackplaneDesign.panel) } }
        .onChange(of: phase) { _, now in if now != .active { checkpoint += 1 } }
        .accessibilityIdentifier("data.silk")
    }
}

private struct SilkWKView: UIViewRepresentable {
    let url: URL
    let token: String
    let checkpoint: Int
    let onError: (String) -> Void
    func makeCoordinator() -> Coordinator { Coordinator(self) }
    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.userContentController.addScriptMessageHandler(context.coordinator, contentWorld: .page, name: "silk")
        let view = WKWebView(frame: .zero, configuration: config)
        view.navigationDelegate = context.coordinator
        view.isOpaque = false
        view.backgroundColor = .clear
        var properties: [HTTPCookiePropertyKey: Any] = [.name:"bp_token", .value:token, .domain:url.host ?? "", .path:"/", HTTPCookiePropertyKey("HttpOnly"):"TRUE"]
        if url.scheme == "https" { properties[.secure] = "TRUE" }
        guard let cookie = HTTPCookie(properties: properties) else { return view }
        config.websiteDataStore.httpCookieStore.setCookie(cookie) { [weak view] in
            var request = URLRequest(url: url); request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
            view?.load(request)
        }
        return view
    }
    func updateUIView(_ view: WKWebView, context: Context) {
        context.coordinator.parent = self
        if checkpoint != context.coordinator.checkpoint {
            context.coordinator.checkpoint = checkpoint
            view.callAsyncJavaScript("return await window.__backplaneSilk?.checkpoint()", arguments: [:], in: nil, in: .page) { _ in }
        }
    }
    static func dismantleUIView(_ view: WKWebView, coordinator: Coordinator) {
        coordinator.close(view)
    }
    final class Coordinator: NSObject, WKNavigationDelegate, WKScriptMessageHandlerWithReply {
        var parent: SilkWKView
        var checkpoint = 0
        private var closingView: WKWebView?
        func close(_ view: WKWebView) {
            // The bridge owns the view until checkpoint persistence and saving finish.
            closingView = view
            view.callAsyncJavaScript("return await window.__backplaneSilk?.close()", arguments: [:], in: nil, in: .page) { [weak self] _ in self?.finishClose() }
            DispatchQueue.main.asyncAfter(deadline: .now() + 35) { [weak self] in self?.finishClose() }
        }
        private func finishClose() {
            guard let view = closingView else { return }
            closingView = nil
            view.configuration.userContentController.removeScriptMessageHandler(forName: "silk", contentWorld: .page)
            view.navigationDelegate = nil; view.stopLoading()
        }
        init(_ parent: SilkWKView) { self.parent = parent }
        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
            guard let url = action.request.url, SilkWebPolicy.allows(url, base: parent.url), action.targetFrame != nil else { decisionHandler(.cancel); return }
            decisionHandler(.allow)
        }
        func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { parent.onError(Tr.t("This file could not be read.")) }
        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage, replyHandler: @escaping (Any?, String?) -> Void) {
            guard message.frameInfo.isMainFrame, let url = message.frameInfo.request.url, SilkWebPolicy.allows(url, base: parent.url),
                  let body = message.body as? [String: Any], let name = body["name"] as? String, let mime = body["mime"] as? String, let encoded = body["data"] as? String,
                  let bytes = SilkWebPolicy.download(name: name, mime: mime, encoded: encoded) else { replyHandler(false, nil); return }
            do { try DDownloads.shared.local(bytes, name: name, share: body["share"] as? Bool ?? true); replyHandler(true, nil) }
            catch { parent.onError(Tr.t("This file could not be read.")); replyHandler(false, nil) }
        }
    }
}
