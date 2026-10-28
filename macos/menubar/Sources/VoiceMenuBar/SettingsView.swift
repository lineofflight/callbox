import AppKit
import SwiftUI
import VoiceMenuBarKit

/// The Settings window: General, then a tab for each side of the
/// conversation, your agents' and yours, each a form of what `voice
/// config` offers, with the same choices and help, then About. The
/// window is titled Voice whichever tab shows. Each tab's form carries
/// the title; one on the `TabView` is ignored, and the window would take
/// the tab's name.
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
        .frame(width: 480)
        .onAppear { model.load() }
    }

    private func label(_ tab: SettingsTab) -> some View {
        Label(tab.title, systemImage: tab.symbol)
    }
}

/// Launch at login, and where the settings are saved, laid out as the
/// other tabs are.
struct GeneralTab: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        Form {
            Section {
                LabeledContent("Startup:") {
                    Toggle("Launch at login", isOn: Binding(
                        get: { model.launchAtLogin },
                        set: { model.setLaunchAtLogin($0) }
                    ))
                    .disabled(!model.canLaunchAtLogin)
                }
                if !model.canLaunchAtLogin {
                    Help("Only from an Applications folder.")
                }
            }
            if let config = model.config {
                Section {
                    LabeledContent("Settings:") {
                        Text((config.file as NSString).abbreviatingWithTildeInPath)
                            .textSelection(.enabled)
                    }
                }
            }
            Errors(error: model.error)
        }
        .formStyle(.columns)
        .padding(24)
        .navigationTitle("Voice")
    }
}

/// The voice, with a button to hear it, and the volume, laid out as
/// macOS's own settings are: labels in a column, and help, small and
/// muted, only under a setting its label and value don't explain.
struct AgentsTab: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        Form {
            if let config = model.config {
                Section {
                    LabeledContent("Voice:") {
                        HStack {
                            Picker("Voice", selection: Binding(
                                get: { model.voice },
                                set: { model.voice = $0; model.change(.voice($0)) }
                            )) {
                                ForEach(voiceSections(config.say.voice.choices), id: \.title) { section in
                                    Section(section.title) {
                                        ForEach(section.voices) { voice in
                                            Text(voice.name).tag(voice.id)
                                        }
                                    }
                                }
                            }
                            .labelsHidden()
                            .fixedSize()
                            Button { model.preview() } label: {
                                Image(systemName: "play.fill")
                            }
                            .help("Hear \(model.voiceName)")
                        }
                    }
                }
                Section {
                    LabeledContent("Volume:") {
                        HStack {
                            Slider(value: $model.volume, in: config.say.volume.min...config.say.volume.max)
                                .frame(width: 180)
                                .onChange(of: model.volume) { _, _ in model.volumeChanged() }
                            Text(String(format: "%.2f", model.steppedVolume))
                                .monospacedDigit()
                                .foregroundStyle(.secondary)
                        }
                    }
                }
                Errors(error: model.error)
            } else {
                Loading(error: model.error)
            }
        }
        .formStyle(.columns)
        .padding(24)
        .navigationTitle("Voice")
    }
}

/// Dictation's switch, then the key, the language, the volume while you
/// dictate, the sound, history and the command run as one starts, laid
/// out as `AgentsTab` is, and grayed out while the switch is off.
struct YouTab: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        let dictation = model.dictation
        Form {
            Section {
                LabeledContent("Dictation:") {
                    Toggle("Dictation", isOn: Binding(
                        get: { dictation.on },
                        set: { model.turnListen($0) }
                    ))
                    .toggleStyle(.switch)
                    .labelsHidden()
                    .disabled(!dictation.enabled)
                }
                if let note = dictation.note {
                    Help(note)
                }
            }
            if let config = model.config {
                Group {
                    Section {
                        Picker("Key:", selection: Binding(
                            get: { model.key },
                            set: { model.key = $0; model.change(.listenKey($0)) }
                        )) {
                            ForEach(config.listen.key.choices) { Text($0.label).tag($0.id) }
                        }
                        .fixedSize()
                        Help(config.listen.key.help)
                    }
                    Section {
                        Picker("Language:", selection: Binding(
                            get: { model.language },
                            set: { model.language = $0; model.change(.listenLanguage($0)) }
                        )) {
                            ForEach(config.listen.language.choices) { Text($0.label).tag($0.id) }
                        }
                        .fixedSize()
                        Help(config.listen.language.help)
                    }
                    Section {
                        Picker("Volume:", selection: Binding(
                            get: { model.level },
                            set: { model.level = $0; model.change(.listenVolume($0)) }
                        )) {
                            ForEach(config.listen.volume.choices, id: \.self) { Text("\($0)%").tag($0) }
                        }
                        .fixedSize()
                        Help(config.listen.volume.help)
                    }
                    Section {
                        LabeledContent("Sound:") {
                            Toggle("Play a sound as dictation starts and stops", isOn: Binding(
                                get: { model.sounds },
                                set: { model.sounds = $0; model.change(.listenSounds($0)) }
                            ))
                        }
                        LabeledContent("History:") {
                            Toggle("Keep the last 10 dictations", isOn: Binding(
                                get: { model.history },
                                set: { model.history = $0; model.change(.listenHistory($0)) }
                            ))
                        }
                    }
                    Section {
                        TextField("On start:", text: Binding(
                            get: { model.onStart },
                            set: { model.typeCommand($0) }
                        ), prompt: Text("none"))
                            .onSubmit { model.saveCommand() }
                        Help(config.listen.onStart.help)
                    }
                }
                .disabled(!dictation.on)
                Errors(error: model.error)
            } else {
                Loading(error: model.error)
            }
        }
        .formStyle(.columns)
        .padding(24)
        .navigationTitle("Voice")
    }
}

/// A setting's help under it, small and muted, as macOS's own settings
/// have it.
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
            .padding(.bottom, 8)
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
        .navigationTitle("Voice")
    }
}

/// Report an Issue…, large, in glass where macOS has it, as Tailscale's
/// About has it.
private struct ReportButton: View {
    var body: some View {
        let button = Button("Report an Issue…") { NSWorkspace.shared.open(About.reportIssue) }
            .controlSize(.large)
        if #available(macOS 26, *) {
            button.buttonStyle(.glass)
        } else {
            button
        }
    }
}

/// Why the last read or write failed, if one did.
private struct Errors: View {
    let error: String?

    var body: some View {
        if let error {
            Section {
                Text(error).foregroundStyle(.red)
            }
        }
    }
}

/// Before the settings are read, or when they could not be.
private struct Loading: View {
    let error: String?

    var body: some View {
        Section {
            if let error {
                Text(error).foregroundStyle(.red)
            } else {
                ProgressView().controlSize(.small)
            }
        }
    }
}
