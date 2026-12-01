import Foundation
var failed = 0
func check(_ condition: Bool, _ name: String) { if !condition { failed += 1; print("FAIL \(name)") } }
let base = URL(string: "https://studio.tail.ts.net:8449/overprint-pane/?thread=one")!
check(SilkWebPolicy.allows(URL(string: "https://STUDIO.tail.ts.net:8449/overprint-pane/editor.js")!, base: base), "same-origin editor")
for value in ["https://other.example/overprint-pane/", "https://studio.tail.ts.net:8450/overprint-pane/", "http://studio.tail.ts.net:8449/overprint-pane/", "https://user@studio.tail.ts.net:8449/overprint-pane/", "https://studio.tail.ts.net:8449/settings", "file:///overprint-pane/"] { check(!SilkWebPolicy.allows(URL(string: value)!, base: base), "refuses \(value)") }
let zip = Data([80, 75, 3, 4, 1]).base64EncodedString()
check(SilkWebPolicy.download(name: "board.jlcpcb-colour.zip", mime: "application/zip", encoded: zip) != nil, "ZIP export")
for name in ["../private.zip", "/private.zip", "a\\private.zip", ".hidden.zip", "a\n.zip", "board.apk"] { check(SilkWebPolicy.download(name: name, mime: "application/zip", encoded: zip) == nil, "refuses filename") }
check(SilkWebPolicy.download(name: "board.zip", mime: "application/zip", encoded: "broken") == nil, "invalid base64")
let backup = Data("{\"version\":1,\"artwork\":[]}".utf8).base64EncodedString()
check(SilkWebPolicy.download(name: "board.overprint", mime: "application/json", encoded: backup) != nil, "portable backup")
check(SilkWebPolicy.download(name: "board.zip", mime: "application/zip", encoded: backup) == nil, "JSON cannot become ZIP")
print("Silk policy failures: \(failed)")
exit(failed == 0 ? 0 : 1)
