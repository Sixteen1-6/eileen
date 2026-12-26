// The same for SwiftUI. It never merges.
import AppKit
import SwiftUI

struct Everything: View {
    @State var mine = "what the user has begun"
    @State var name = "old"
    @State var count = 7
    @State var tall = "old"
    @State var long = "A first line.\nA second line."
    @State var level = 30.0
    @State var steps = 3
    @State var town = "old"
    @FocusState var focus: String?
    var body: some View {
        VStack(alignment: .leading) {
            TextField("mine", text: $mine).focused($focus, equals: "mine")
            TextField("name", text: $name).focused($focus, equals: "name").onChange(of: name) { _, now in heard("name '\(now)'") }.onSubmit { heard("submits '\(name)'") }
            TextField("count", value: $count, format: .number).focused($focus, equals: "count").onChange(of: count) { _, now in heard("count \(now)") }.onSubmit { heard("submits count \(count)") }
            TextField("tall", text: $tall, axis: .vertical).lineLimit(2...4).focused($focus, equals: "tall").onChange(of: tall) { _, now in heard("tall '\(now)'") }
            TextEditor(text: $long).frame(height: 50).accessibilityLabel("long").focused($focus, equals: "long").onChange(of: long) { _, now in heard("long '\(now)'") }
            Form { TextField("town", text: $town).onChange(of: town) { _, now in heard("town '\(now)'") } }.formStyle(.grouped).frame(height: 70)
            Slider(value: $level, in: 0...100) { Text("slider") }.onChange(of: level) { _, now in heard("slider \(now)") }
            Stepper("stepper", value: $steps).onChange(of: steps) { _, now in heard("stepper \(now)") }
        }.padding(10).frame(width: 320).onChange(of: focus) { _, now in heard("the keys go to \(now ?? "nothing")") }.onAppear { focus = "mine" }
    }
}

var journal = ""
func heard(_ line: String) {
    guard let file = FileHandle(forWritingAtPath: journal) else { return }
    file.seekToEndOfFile(); file.write((line + "\n").data(using: .utf8)!); file.closeFile()
}

@main struct Program {
    @MainActor static func main() {
        let folder = CommandLine.arguments[1]
        journal = folder + "/journal"
        try! "".write(toFile: journal, atomically: false, encoding: .utf8)
        let app = NSApplication.shared
        app.setActivationPolicy(.regular)
        let window = NSWindow(contentRect: NSRect(x: 60, y: 40, width: 340, height: 460), styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        window.title = "Swift Fields"
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: Everything())
        window.makeKeyAndOrderFront(nil)
        try! "\(getpid())".write(toFile: folder + "/pid", atomically: true, encoding: .utf8)
        DispatchQueue.main.asyncAfter(deadline: .now() + 900) { exit(0) }
        app.run()
    }
}
