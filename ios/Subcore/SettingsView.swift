import SwiftUI

struct SettingsView: View {
    @EnvironmentObject var hub: HubClient
    @State private var newLabel = ""
    @State private var newTime = "20:30"
    @State private var newPrompt = ""

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("https://your-mac.tailnet.ts.net", text: $hub.hubBaseURL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .keyboardType(.URL)

                    SecureField("IOS_INGEST_TOKEN (optional)", text: $hub.iosIngestToken)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()

                    HStack {
                        Button("Connect & Sync") {
                            Task { await hub.refreshAll() }
                        }
                        Spacer()
                        HStack(spacing: 6) {
                            Circle()
                                .fill(hub.isConnected ? Color.green : Color.orange)
                                .frame(width: 8, height: 8)
                            Text(hub.isConnected ? "Connected" : "Offline")
                                .font(.caption)
                                .foregroundStyle(SubcoreTheme.secondary)
                        }
                    }
                } header: {
                    Text("Mac Hub Connection")
                } footer: {
                    Text("Run `tailscale serve --bg 8080` on your Mac Hub, then enter your Tailscale HTTPS hostname here.")
                }

                Section("Scheduled Check-ins") {
                    if hub.checkins.isEmpty {
                        Text("Connect to your Mac Hub to manage proactive triggers and daily check-ins.")
                            .font(.footnote)
                            .foregroundStyle(SubcoreTheme.secondary)
                    } else {
                        ForEach(hub.checkins, id: \.triggerKey) { item in
                            HStack(alignment: .center) {
                                VStack(alignment: .leading, spacing: 3) {
                                    Text(item.label)
                                        .font(.subheadline.weight(.medium))
                                    Text(item.kind == "daily" ? "Daily · \(item.triggerKey)" : "Trigger · \(item.triggerKey.replacingOccurrences(of: "_", with: " "))")
                                        .font(.caption2)
                                        .foregroundStyle(SubcoreTheme.secondary)
                                    Text(item.prompt)
                                        .font(.caption)
                                        .foregroundStyle(SubcoreTheme.faint)
                                        .lineLimit(2)
                                }
                                Spacer()
                                Toggle("", isOn: Binding(
                                    get: { item.enabled },
                                    set: { nextVal in
                                        var updated = item
                                        updated.enabled = nextVal
                                        Task { await hub.upsertCheckin(updated) }
                                    }
                                ))
                                .labelsHidden()
                            }
                            .swipeActions(edge: .trailing) {
                                if item.kind == "daily", let id = item.id {
                                    Button(role: .destructive) {
                                        Task { await hub.deleteCheckin(id: id) }
                                    } label: {
                                        Label("Delete", systemImage: "trash")
                                    }
                                }
                            }
                        }
                    }
                }

                Section("Add Daily Check-in") {
                    TextField("Label (e.g. Evening Wind-Down)", text: $newLabel)
                    TextField("Time (24h HH:MM)", text: $newTime)
                        .keyboardType(.numbersAndPunctuation)
                    TextField("What should Subcore check in about?", text: $newPrompt)
                    Button("Add Check-in") {
                        let lbl = newLabel.trimmingCharacters(in: .whitespacesAndNewlines)
                        let tm = newTime.trimmingCharacters(in: .whitespacesAndNewlines)
                        let pr = newPrompt.trimmingCharacters(in: .whitespacesAndNewlines)
                        guard !lbl.isEmpty, !tm.isEmpty, !pr.isEmpty else { return }
                        let item = ScheduledCheckin(
                            id: nil,
                            label: lbl,
                            kind: "daily",
                            triggerKey: tm,
                            prompt: pr,
                            cooldownMin: 1440,
                            enabled: true,
                            lastFiredAt: nil
                        )
                        newLabel = ""
                        newPrompt = ""
                        Task { await hub.upsertCheckin(item) }
                    }
                    .disabled(!hub.isConnected || newLabel.isEmpty || newPrompt.isEmpty)
                }

                Section("About") {
                    LabeledContent("Version", value: "0.2.0")
                    LabeledContent("Bundle ID", value: "com.camggould.subcore")
                }
            }
            .scrollContentBackground(.hidden)
            .background(SubcoreTheme.canvas)
            .navigationTitle("Hub Settings")
            .navigationBarTitleDisplayMode(.inline)
        }
    }
}
