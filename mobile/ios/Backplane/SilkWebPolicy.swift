import Foundation

/// The hub editor is the only page that receives a device credential or native download bridge.
enum SilkWebPolicy {
    static let maxBytes = 20 * 1024 * 1024
    static func sameOrigin(_ url: URL, _ base: URL) -> Bool {
        func port(_ u: URL) -> Int? { u.port ?? (u.scheme?.lowercased() == "https" ? 443 : u.scheme?.lowercased() == "http" ? 80 : nil) }
        return ["http", "https"].contains(url.scheme?.lowercased() ?? "") && url.scheme?.lowercased() == base.scheme?.lowercased() && url.host?.lowercased() == base.host?.lowercased() && port(url) == port(base) && url.user == nil && url.password == nil
    }
    static func allows(_ url: URL, base: URL) -> Bool { sameOrigin(url, base) && url.path.hasPrefix("/overprint-pane/") && !url.path.split(separator: "/").contains(where: { $0 == "." || $0 == ".." }) }
    static func download(name: String, mime: String, encoded: String) -> Data? {
        guard !name.isEmpty, name.utf8.count <= 200, !name.hasPrefix("."), !name.contains("/"), !name.contains("\\"), !name.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }), encoded.utf8.count <= (maxBytes + 2) / 3 * 4,
              let bytes = Data(base64Encoded: encoded), !bytes.isEmpty, bytes.count <= maxBytes else { return nil }
        if mime == "application/zip", name.hasSuffix(".zip"), bytes.starts(with: [0x50, 0x4b, 0x03, 0x04]) { return bytes }
        if mime == "application/json", name.hasSuffix(".overprint"), let document = try? JSONSerialization.jsonObject(with: bytes) as? [String: Any], document["version"] as? Int == 1 { return bytes }
        return nil
    }
}
