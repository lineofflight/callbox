import AppKit
import SwiftUI
import VoiceMenuBarKit

/// The Settings window: General, then a tab for each side of the
/// conversation, your agents' and yours, each a form of what `voice
/// config` offers, with the same choices and help, then About. The
/// window is titled Voice Settings whichever tab shows. Each tab's form
/// carries the title; one on the `TabView` is ignored, and the window
/// would take the tab's name.
struct SettingsView: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        TabView(selection: $model.tab) {
            GeneralTab(model: model)
                .tabItem { label(.general) }
                .tag(SettingsTab.general)
            AgentsTab(model: model)
                .tabItem { label(.agents) }
                .tag(SettingsTab.agents)
            YouTab(model: model)
                .tabItem { label(.you) }
                .tag(SettingsTab.you)
            AboutTab(model: model)
                .tabItem { label(.about) }
                .tag(SettingsTab.about)
        }
        .frame(width: 520)
        .onAppear { model.load() }
    }

    private func label(_ tab: SettingsTab) -> some View {
        Label(tab.title, systemImage: tab.symbol)
    }
}

/// Launch at login, and where the settings are saved.
struct GeneralTab: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        Rows {
            Row("Startup:", help: model.canLaunchAtLogin ? nil : "Only from an Applications folder.") {
                Toggle("Launch at login", isOn: Binding(
                    get: { model.launchAtLogin },
                    set: { model.setLaunchAtLogin($0) }
                ))
                .disabled(!model.canLaunchAtLogin)
            }
            if let config = model.config {
                Row("Settings:") {
                    Text((config.file as NSString).abbreviatingWithTildeInPath)
                        .textSelection(.enabled)
                }
            }
            Errors(error: model.error)
        }
    }
}

/// The voice, with a button to hear it, the volume, and the quiet hours.
/// The character agents speak in is left to `voice config set
/// speech.character`.
struct AgentsTab: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        Rows {
            if let config = model.config {
                Row("Voice:") {
                    HStack {
                        Picker("Voice", selection: Binding(
                            get: { model.voice },
                            set: { model.voice = $0; model.change(.speechVoice($0)) }
                        )) {
                            ForEach(voiceSections(config.speech.voice.choices), id: \.title) { section in
                                Section(section.title) {
                                    ForEach(section.voices) { voice in
                                        Text(voice.name).tag(voice.id)
                                    }
                                }
                            }
                        }
                        .labelsHidden()
                        .fixedSize()
                        // Worded as System Settings' Spoken Content words it.
                        Button("Play Sample") { model.preview() }
                            .help("Hear \(model.voiceName)")
                    }
                }
                Row("Volume:") {
                    HStack {
                        Slider(value: $model.volume, in: config.speech.volume.min...config.speech.volume.max)
                            .frame(width: 180)
                            .onChange(of: model.volume) { _, _ in model.volumeChanged() }
                        Text("\(Int((model.steppedVolume * 100).rounded()))%")
                            .monospacedDigit()
                            .foregroundStyle(.secondary)
                    }
                }
                if config.speech.quietHours != nil {
                    Row("Quiet hours:") {
                        Toggle("Mute agents every day", isOn: Binding(
                            get: { model.quiet },
                            set: { model.quiet = $0; model.quietHoursChanged() }
                        ))
                        HStack {
                            Text("From")
                            DatePicker("From", selection: model.quietTime(\.start), displayedComponents: .hourAndMinute)
                                .labelsHidden()
                            Text("to")
                            DatePicker("To", selection: model.quietTime(\.end), displayedComponents: .hourAndMinute)
                                .labelsHidden()
                        }
                        .disabled(!model.quiet)
                    }
                }
                Errors(error: model.error)
            } else {
                Loading(error: model.error)
            }
        }
    }
}

/// Dictation's switch, then the key, the language, fixing mistakes, which
/// English alone does, the volume while you dictate, the sound and
/// history, grayed out while the switch is off.
struct YouTab: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        let dictation = model.dictation
        Rows {
            Row("Dictation:", help: dictation.note) {
                Toggle("Dictation", isOn: Binding(
                    get: { dictation.on },
                    set: { model.turnDictation($0) }
                ))
                .toggleStyle(.switch)
                .labelsHidden()
                .disabled(!dictation.enabled)
            }
            if let config = model.config {
                Group {
                    Row("Key:", help: config.dictation.key.help) {
                        Picker("Key", selection: Binding(
                            get: { model.key },
                            set: { model.key = $0; model.change(.dictationKey($0)) }
                        )) {
                            ForEach(config.dictation.key.choices) { Text($0.label).tag($0.id) }
                        }
                        .labelsHidden()
                        .fixedSize()
                    }
                    Row("Language:") {
                        Picker("Language", selection: Binding(
                            get: { model.language },
                            set: { model.language = $0; model.change(.dictationLanguage($0)) }
                        )) {
                            ForEach(config.dictation.language.choices) { Text($0.label).tag($0.id) }
                        }
                        .labelsHidden()
                        .fixedSize()
                    }
                    Row("Mistakes:", help: config.dictation.fix.help) {
                        Toggle("Fix mistakes when I let go", isOn: Binding(
                            get: { model.fix },
                            set: { model.fix = $0; model.change(.dictationFix($0)) }
                        ))
                        .disabled(model.language != "english")
                    }
                    Row("Background volume:", help: config.dictation.background.volume.help) {
                        HStack {
                            Slider(value: $model.level, in: config.dictation.background.volume.range)
                                .frame(width: 180)
                                .onChange(of: model.level) { _, _ in model.levelChanged() }
                            Text("\(model.steppedLevel)%")
                                .monospacedDigit()
                                .foregroundStyle(.secondary)
                        }
                    }
                    Row("Sound:") {
                        Toggle("Play a sound as dictation starts and stops", isOn: Binding(
                            get: { model.sounds },
                            set: { model.sounds = $0; model.change(.dictationSounds($0)) }
                        ))
                    }
                    Row("Window:") {
                        Toggle("Show on screen while dictating", isOn: $model.showHud)
                    }
                    Row("History:") {
                        Toggle("Keep the last 10 dictations", isOn: Binding(
                            get: { model.history },
                            set: { model.history = $0; model.change(.dictationHistory($0)) }
                        ))
                    }
                }
                .disabled(!dictation.on)
                Errors(error: model.error)
            } else {
                Loading(error: model.error)
            }
        }
    }
}

/// A tab's settings, laid out as Tailscale's are: labels bold and
/// right-aligned in a column of their own, each setting beside its label
/// with its help under it, and room between them.
private struct Rows<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 10, verticalSpacing: 18) {
            content
        }
        .padding(24)
        .frame(maxWidth: .infinity)
        .navigationTitle("Voice Settings")
    }
}

/// One setting: its label, the control, and the help, if any.
private struct Row<Content: View>: View {
    let label: String
    let help: String?
    @ViewBuilder let content: Content

    init(_ label: String, help: String? = nil, @ViewBuilder content: () -> Content) {
        self.label = label
        self.help = help
        self.content = content()
    }

    var body: some View {
        GridRow {
            Text(label)
                .fontWeight(.semibold)
                .frame(minWidth: 90, alignment: .trailing)
                .gridColumnAlignment(.trailing)
            // At a width of its own, so help wraps there and every tab's
            // columns line up.
            VStack(alignment: .leading, spacing: 6) {
                content
                if let help {
                    Help(help)
                }
            }
            .frame(width: 360, alignment: .leading)
        }
    }
}

/// A setting's help under it, small and muted.
private struct Help: View {
    let text: String

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        Text(sentence(text))
            .font(.callout)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// What Voice is, laid out as Tailscale's About is: the app icon with
/// the name, the version and the links beside it, Report an Issue…
/// under them, then what Voice is and whose it is, small, at the foot.
struct AboutTab: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        VStack(spacing: 20) {
            HStack(alignment: .center, spacing: 24) {
                Image(nsImage: NSApp.applicationIconImage)
                    .resizable()
                    .frame(width: 140, height: 140)
                VStack(alignment: .leading, spacing: 4) {
                    Text("Voice")
                        .font(.title2)
                        .fontWeight(.semibold)
                    if let version = model.about.version {
                        Text(version).foregroundStyle(.secondary)
                    }
                    VStack(alignment: .leading, spacing: 6) {
                        ForEach(model.about.links) { link in
                            Button(link.title) { model.open(link) }
                                .buttonStyle(.link)
                        }
                    }
                    .padding(.top, 8)
                }
            }
            ReportButton()
            VStack(spacing: 8) {
                Text(About.summary)
                Text(About.models)
                Text(About.footer)
            }
            .font(.callout)
            .foregroundStyle(.secondary)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
        }
        .padding(24)
        .frame(maxWidth: .infinity)
        .navigationTitle("Voice Settings")
    }
}

/// Report an Issue…, large, as Tailscale's About has it.
private struct ReportButton: View {
    var body: some View {
        Button("Report an Issue…") { NSWorkspace.shared.open(About.reportIssue) }
            .controlSize(.large)
    }
}

/// Why the last read or write failed, if one did, across both columns.
private struct Errors: View {
    let error: String?

    var body: some View {
        if let error {
            Text(error).foregroundStyle(.red)
        }
    }
}

/// Before the settings are read, or when they could not be.
private struct Loading: View {
    let error: String?

    var body: some View {
        if let error {
            Text(error).foregroundStyle(.red)
        } else {
            ProgressView().controlSize(.small)
        }
    }
}
