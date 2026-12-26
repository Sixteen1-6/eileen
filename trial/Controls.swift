// The same for SwiftUI, in which many newer apps are written. It never merges.
import AppKit
import SwiftUI

struct Person: Identifiable { let id: Int; let name: String; let town: String }

struct Everything: View {
    @State var on = true
    @State var level = 30.0
    @State var steps = 3
    @State var name = ""
    @State var secret = "hunter2"
    @State var long = "A first line.\nA second line."
    @State var colour = "Red"
    @State var view = "Week"
    @State var open = true
    @State var picked: Int?
    @State var asks = false
    @State var tab = 0
    let people = (0..<200).map { Person(id: $0, name: "Person \($0)", town: "Town \($0)") }
    var body: some View {
        HStack(alignment: .top) {
            VStack(alignment: .leading) { buttons; choices; others }.frame(width: 280)
            VStack(alignment: .leading) { fields; more }.frame(width: 320)
            VStack { lists }.frame(width: 380)
        }.padding(8).onChange(of: picked) { _, now in heard("picks \(String(describing: now))") }.onChange(of: tab) { _, now in heard("tab \(now)") }
    }
    @ViewBuilder var buttons: some View {
                Button("Plain Button") { heard("plain") }
                Button { heard("picture") } label: { Image(systemName: "trash") }
                Button { heard("named") } label: { Image(systemName: "star") }.accessibilityLabel("Favorite")
                Button { heard("two texts") } label: { VStack { Text("First text"); Text("Second text") } }
                Button("Grey Button") { heard("grey") }.disabled(true)
    }
    @ViewBuilder var choices: some View {
                Toggle("Check Me", isOn: $on)
                Toggle("The Switch", isOn: $on).toggleStyle(.switch)
                Picker("Colour", selection: $colour) { ForEach(["Red", "Green", "Blue"], id: \.self) { Text($0) } }.frame(width: 200)
                Picker("Span", selection: $view) { ForEach(["Day", "Week", "Month"], id: \.self) { Text($0) } }.pickerStyle(.segmented).frame(width: 240)
                Picker("Radio", selection: $view) { ForEach(["Day", "Week", "Month"], id: \.self) { Text($0) } }.pickerStyle(.radioGroup)
    }
    @ViewBuilder var others: some View {
                Slider(value: $level, in: 0...100) { Text("Loudness") }.frame(width: 220)
                Stepper("Steps: \(steps)", value: $steps)
                Menu("More") { Button("Copy It") { heard("copy") }; Button("Delete It") { heard("delete") } }.frame(width: 120)
                Link("The Manual", destination: URL(string: "https://example.com/manual")!)
                Text("Read [the notes](https://example.com/notes) first.")
                DisclosureGroup("Details", isExpanded: $open) { Text("Inside the details") }.frame(width: 200)
                Text("Tap Me").onTapGesture { heard("tapped") }
                Button("Ask Me…") { asks = true }.alert("Do you want to go on?", isPresented: $asks) { Button("Go On") { heard("goes on") }; Button("Cancel", role: .cancel) {} }
    }
    @ViewBuilder var fields: some View {
                TextField("Your name", text: $name).onChange(of: name) { _, now in heard("name '\(now)'") }.onSubmit { heard("submits '\(name)'") }
                SecureField("Password", text: $secret)
                TextEditor(text: $long).frame(height: 60).onChange(of: long) { _, now in heard("long '\(now)'") }
                Form { Toggle("In A Form", isOn: $on); TextField("Town", text: $name); LabeledContent("Version", value: "1.2") }.formStyle(.grouped).frame(height: 170)
    }
    @ViewBuilder var more: some View {
                TabView(selection: $tab) { Text("General page").tabItem { Text("General") }.tag(0); Text("Advanced page").tabItem { Text("Advanced") }.tag(1) }.frame(height: 90)
                ProgressView(value: 0.4)
                ScrollView { LazyVStack { ForEach(0..<300, id: \.self) { Text("Lazy \($0)") } } }.frame(height: 80)
    }
    @ViewBuilder var lists: some View {
                List(people, selection: $picked) { person in HStack { Image(systemName: "person"); Text(person.name); Spacer(); Text(person.town) } }.frame(height: 200)
                Table(people) { TableColumn("Name", value: \.name); TableColumn("Town", value: \.town) }.frame(height: 200)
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
        let window = NSWindow(contentRect: NSRect(x: 60, y: 40, width: 1020, height: 640), styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        window.title = "Swift Controls"
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: Everything())
        window.makeKeyAndOrderFront(nil)
        try! "\(getpid())".write(toFile: folder + "/pid", atomically: true, encoding: .utf8)
        DispatchQueue.main.asyncAfter(deadline: .now() + 900) { exit(0) }
        app.run()
    }
}
