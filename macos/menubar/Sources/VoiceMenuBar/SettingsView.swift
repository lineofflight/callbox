import AppKit
import SwiftUI
import VoiceMenuBarKit

/// The Settings window: say's tab and listen's, each a grouped form of
/// what `voice config` offers, with the same choices and help, then
/// About. The window is titled Voice whichever tab shows: the tabs name
/// the parts, the window the app. Each tab's form carries the title; one
/// on the `TabView` is ignored, and the window would take the tab's name.
struct SettingsView: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        TabView(selection: $model.tab) {
            SayTab(model: model)
                .tabItem { Label("Say", systemImage: "speaker.wave.2") }
                .tag(SettingsModel.Tab.say)
            ListenTab(model: model)
                .tabItem { Label("Listen", systemImage: "mic") }
                .tag(SettingsModel.Tab.listen)
            AboutTab(model: model)
                .tabItem { Label("About", systemImage: "info.circle") }
                .tag(SettingsModel.Tab.about)
        }
        .frame(width: 440)
        .onAppear { model.load() }
    }
}

/// The voice and the volume.
struct SayTab: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        Form {
            if let config = model.config {
                Section {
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
                    LabeledContent("Preview") {
                        Button("Hi, I'm \(model.voiceName).") { model.preview() }
                    }
                } footer: {
                    Text(config.say.voice.help)
                }
                Section {
                    LabeledContent("Volume") {
                        HStack {
                            Slider(
                                value: $model.volume,
                                in: config.say.volume.min...config.say.volume.max,
                                step: config.say.volume.step
                            )
                            .onChange(of: model.volume) { _, _ in model.volumeChanged() }
                            Text(String(format: "%.2f", model.volume))
                                .monospacedDigit()
                                .foregroundStyle(.secondary)
                                .frame(width: 36, alignment: .trailing)
                        }
                    }
                } footer: {
                    Text(config.say.volume.help)
                }
                Footer(file: config.file, error: model.error)
            } else {
                Loading(error: model.error)
            }
        }
        .formStyle(.grouped)
        .navigationTitle("Voice")
    }
}

/// The key, the language, the sounds, the volume while you dictate, the
/// command run as one starts, and history.
struct ListenTab: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        Form {
            if let config = model.config {
                Section {
                    Picker("Key", selection: Binding(
                        get: { model.key },
                        set: { model.key = $0; model.change(.listenKey($0)) }
                    )) {
                        ForEach(config.listen.key.choices) { Text($0.label).tag($0.id) }
                    }
                } footer: {
                    Text(config.listen.key.help)
                }
                Section {
                    Picker("Language", selection: Binding(
                        get: { model.language },
                        set: { model.language = $0; model.change(.listenLanguage($0)) }
                    )) {
                        ForEach(config.listen.language.choices) { Text($0.label).tag($0.id) }
                    }
                } footer: {
                    Text(config.listen.language.help)
                }
                Section {
                    Toggle("Sounds", isOn: Binding(
                        get: { model.sounds },
                        set: { model.sounds = $0; model.change(.listenSounds($0)) }
                    ))
                } footer: {
                    Text(config.listen.sounds.help)
                }
                Section {
                    Picker("Volume", selection: Binding(
                        get: { model.level },
                        set: { model.level = $0; model.change(.listenVolume($0)) }
                    )) {
                        ForEach(config.listen.volume.choices, id: \.self) { Text("\($0)%").tag($0) }
                    }
                } footer: {
                    Text(config.listen.volume.help)
                }
                Section {
                    TextField("On start", text: Binding(
                        get: { model.onStart },
                        set: { model.typeCommand($0) }
                    ), prompt: Text("none"))
                        .onSubmit { model.saveCommand() }
                } footer: {
                    Text(config.listen.onStart.help)
                }
                Section {
                    Toggle("History", isOn: Binding(
                        get: { model.history },
                        set: { model.history = $0; model.change(.listenHistory($0)) }
                    ))
                } footer: {
                    Text(config.listen.history.help)
                }
                Footer(file: config.file, error: model.error)
            } else {
                Loading(error: model.error)
            }
        }
        .formStyle(.grouped)
        .navigationTitle("Voice")
    }
}

/// What Voice is: the app icon, the name, the version and a line from
/// the README, the project page, the license and the notices, and whose
/// work you hear and see.
struct AboutTab: View {
    @ObservedObject var model: SettingsModel

    var body: some View {
        Form {
            Section {
                VStack(spacing: 4) {
                    Image(nsImage: NSApp.applicationIconImage)
                        .resizable()
                        .frame(width: 128, height: 128)
                    Text("Voice")
                        .font(.title)
                        .fontWeight(.semibold)
                    if let version = model.about.version {
                        Text(version).foregroundStyle(.secondary)
                    }
                    Text(About.summary)
                        .multilineTextAlignment(.center)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.top, 8)
                    HStack(spacing: 16) {
                        ForEach(model.about.links) { link in
                            Button(link.title) { model.open(link) }
                                .buttonStyle(.link)
                        }
                    }
                    .padding(.top, 8)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 8)
            }
            Section("Credits") {
                ForEach(About.credits) { credit in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(credit.part)
                        Text(credit.text)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        }
        .formStyle(.grouped)
        .scrollDisabled(true)
        .fixedSize(horizontal: false, vertical: true)
        .navigationTitle("Voice")
    }
}

/// Where the settings are saved, and the last error if any.
private struct Footer: View {
    let file: String
    let error: String?

    var body: some View {
        Section {
            LabeledContent("Saved to", value: file)
            if let error {
                Text(error).foregroundStyle(.red)
            }
        } footer: {
            Text("voice reads the file again as it changes.")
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
