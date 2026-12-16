import SwiftUI

struct ConnectionsSettingsView: View {
    @EnvironmentObject var hub: HubClient
    var initialAgentId: String? = nil

    @State private var selectedAgentId: String = ""
    @State private var itemsByAgent: [String: [ConnectionDirectoryItem]] = [:]
    @State private var isLoading = false
    @State private var pendingIds: Set<String> = []
    @State private var loadError: String?
    @State private var editingItem: ConnectionDirectoryItem?
    @State private var loadSeq = 0

    private var items: [ConnectionDirectoryItem] {
        itemsByAgent[effectiveAgentId] ?? []
    }

    private struct AgentChoice: Identifiable {
        let id: String
        let name: String
        let accent: String
        let avatarPath: String?
    }

    private struct ConnectionGroup: Identifiable {
        let id: String
        let title: String
        let activeCount: Int
        let totalCount: Int
        let items: [ConnectionDirectoryItem]
    }

    private var agentChoices: [AgentChoice] {
        if !hub.agents.isEmpty {
            return hub.agents.map {
                AgentChoice(
                    id: $0.id,
                    name: $0.name.isEmpty ? $0.id : $0.name,
                    accent: $0.accent ?? "#38bdf8",
                    avatarPath: $0.avatarUrl
                )
            }
        }
        if !hub.inboxDms.isEmpty {
            return hub.inboxDms.map {
                AgentChoice(
                    id: $0.agentId,
                    name: $0.name.isEmpty ? $0.agentId : $0.name,
                    accent: $0.accent,
                    avatarPath: $0.avatarUrl
                )
            }
        }
        return [
            AgentChoice(
                id: hub.activeAgentId,
                name: hub.snapshot?.identity?.name ?? "Companion",
                accent: "#38bdf8",
                avatarPath: hub.snapshot?.identity?.avatarUrl
            )
        ]
    }

    private var effectiveAgentId: String {
        if !selectedAgentId.isEmpty { return selectedAgentId }
        if let initId = initialAgentId, !initId.isEmpty { return initId }
        return hub.activeAgentId
    }

    private var selectedAgentName: String {
        agentChoices.first(where: { $0.id == effectiveAgentId })?.name ?? "Agent"
    }

    private var groupedItems: [ConnectionGroup] {
        var buckets: [String: [ConnectionDirectoryItem]] = [:]
        for item in items {
            let key = item.category.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            let bucketKey = key.isEmpty ? "other" : key
            buckets[bucketKey, default: []].append(item)
        }
        let preferredOrder = ["agent", "host"]
        let extraKeys = buckets.keys.filter { !preferredOrder.contains($0) }.sorted()
        let orderedKeys = preferredOrder.filter { buckets[$0] != nil } + extraKeys

        return orderedKeys.compactMap { key in
            guard let list = buckets[key], !list.isEmpty else { return nil }
            let title: String
            switch key {
            case "agent":
                title = agentChoices.count > 1 ? selectedAgentName : "Agent"
            case "host":
                title = "Host & Room"
            default:
                title = key.replacingOccurrences(of: "_", with: " ").capitalized
            }
            let activeCount = list.filter { !$0.isOff }.count
            return ConnectionGroup(
                id: key,
                title: title,
                activeCount: activeCount,
                totalCount: list.count,
                items: list
            )
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            if agentChoices.count > 1 {
                agentSelectorBar
            }

            List {
                if !hub.isConnected && items.isEmpty {
                    Section {
                        Text("Connect to your Mac Hub to manage connections.")
                            .font(.footnote)
                            .foregroundStyle(SubcoreTheme.secondary)
                    }
                } else if isLoading && items.isEmpty {
                    Section {
                        HStack {
                            Spacer()
                            ProgressView()
                            Spacer()
                        }
                        .padding(.vertical, 12)
                    }
                } else if let err = loadError, items.isEmpty {
                    Section {
                        VStack(alignment: .leading, spacing: 8) {
                            Text(err)
                                .font(.caption)
                                .foregroundStyle(.orange)
                            Button("Retry") {
                                Task { await loadConnections(for: effectiveAgentId) }
                            }
                        }
                    }
                } else {
                    if let err = loadError {
                        Section {
                            Text(err)
                                .font(.caption)
                                .foregroundStyle(.orange)
                        }
                    }

                    ForEach(groupedItems) { group in
                        Section {
                            ForEach(group.items) { item in
                                connectionRow(item)
                            }
                        } header: {
                            HStack {
                                Text(group.title)
                                Spacer()
                                Text("\(group.activeCount)/\(group.totalCount)")
                                    .foregroundStyle(SubcoreTheme.faint)
                            }
                        }
                    }
                }
            }
            .listStyle(.insetGrouped)
            .scrollContentBackground(.hidden)
            .refreshable {
                await hub.refreshAgents()
                await loadConnections(for: effectiveAgentId)
            }
        }
        .background(SubcoreTheme.canvas)
        .navigationTitle("Connections")
        .navigationBarTitleDisplayMode(.inline)
        .task {
            let target = effectiveAgentId
            selectedAgentId = target
            if target == hub.activeAgentId && !hub.activeConnectionItems.isEmpty {
                itemsByAgent[target] = hub.activeConnectionItems
            }
            async let agentsTask: Void = hub.refreshAgents()
            async let connTask: Void = loadConnections(for: target)
            _ = await (agentsTask, connTask)
        }
        .sheet(item: $editingItem) { item in
            let sheetAgentId = effectiveAgentId
            ConnectionDetailSheet(
                item: item,
                agentId: sheetAgentId,
                onSaved: { snapshot in
                    if let nextItems = snapshot.items {
                        itemsByAgent[sheetAgentId] = nextItems
                    }
                    loadError = nil
                }
            )
            .environmentObject(hub)
        }
    }

    private var agentSelectorBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(agentChoices) { agent in
                    let isSelected = agent.id == effectiveAgentId
                    let accent = Color(hexString: agent.accent)
                    Button {
                        guard agent.id != effectiveAgentId else { return }
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        selectedAgentId = agent.id
                        Task { await loadConnections(for: agent.id) }
                    } label: {
                        HStack(spacing: 7) {
                            AgentAvatarView(
                                url: agent.avatarPath.flatMap { hub.resolvedAssetURL($0, ownerAgentId: agent.id) },
                                fallbackTint: accent,
                                size: 22
                            )
                            Text(agent.name)
                                .font(.subheadline.weight(isSelected ? .semibold : .medium))
                                .foregroundStyle(isSelected ? SubcoreTheme.fg : SubcoreTheme.secondary)
                                .lineLimit(1)
                        }
                        .padding(.leading, 6)
                        .padding(.trailing, 12)
                        .padding(.vertical, 6)
                        .background(
                            Capsule().fill(isSelected ? SubcoreTheme.elevated : SubcoreTheme.surface)
                        )
                        .overlay(
                            Capsule().stroke(isSelected ? accent.opacity(0.65) : SubcoreTheme.hairline, lineWidth: 1)
                        )
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(isSelected ? .isSelected : [])
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
        }
    }

    private func connectionRow(_ item: ConnectionDirectoryItem) -> some View {
        let isBusy = pendingIds.contains(item.id)
        return VStack(alignment: .leading, spacing: 10) {
            Button {
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                editingItem = item
            } label: {
                HStack(spacing: 11) {
                    connectionIcon(for: item)

                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text(item.name)
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(item.isOff ? SubcoreTheme.secondary : SubcoreTheme.fg)
                                .lineLimit(1)

                            if !item.needsSetup, let tag = item.stateTag {
                                Text(tag)
                                    .font(.caption2.weight(.semibold))
                                    .foregroundStyle(item.status == "unconfigured" ? .orange : SubcoreTheme.secondary)
                                    .padding(.horizontal, 6)
                                    .padding(.vertical, 2)
                                    .background(
                                        Capsule().fill(
                                            item.status == "unconfigured"
                                                ? Color.orange.opacity(0.14)
                                                : SubcoreTheme.chipFill
                                        )
                                    )
                            }
                        }

                        if !item.displayDetail.isEmpty {
                            Text(item.displayDetail)
                                .font(.caption)
                                .foregroundStyle(SubcoreTheme.secondary)
                                .lineLimit(1)
                        }
                    }

                    Spacer(minLength: 8)

                    if isBusy {
                        ProgressView().controlSize(.small)
                    } else if item.needsSetup {
                        Text("Set up")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(.orange)
                            .padding(.horizontal, 9)
                            .padding(.vertical, 4)
                            .background(Color.orange.opacity(0.14), in: Capsule())
                    } else {
                        Image(systemName: "chevron.right")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(SubcoreTheme.faint)
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            Picker(
                "\(item.name) permission",
                selection: Binding(
                    get: { item.activePermission },
                    set: { nextPerm in
                        guard nextPerm != item.activePermission else { return }
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        Task { await updatePermission(item: item, to: nextPerm) }
                    }
                )
            ) {
                ForEach(item.permissionOptions) { opt in
                    Text(opt.shortLabel).tag(opt)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .disabled(isBusy || isLoading || !hub.isConnected)
        }
        .padding(.vertical, 4)
    }

    private func connectionIcon(for item: ConnectionDirectoryItem) -> some View {
        let tint: Color
        if item.isOff {
            tint = SubcoreTheme.secondary
        } else if item.status == "unconfigured" {
            tint = .orange
        } else {
            tint = SubcoreTheme.accent
        }
        return ZStack {
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .fill(tint.opacity(item.isOff ? 0.12 : 0.18))
                .frame(width: 28, height: 28)
            Image(systemName: Self.symbolName(for: item.id))
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(tint)
        }
    }

    private static func symbolName(for id: String) -> String {
        switch id {
        case "bluesky": return "at"
        case "apple_music": return "music.note"
        case "web_discovery": return "globe"
        case "creative_builds": return "chevron.left.forwardslash.chevron.right"
        case "physiology": return "waveform.path.ecg"
        case "room_lights": return "lightbulb.fill"
        case "ambient_vision": return "eye.fill"
        case "ambient_soundscape": return "waveform"
        default: return "puzzlepiece.extension.fill"
        }
    }

    private func loadConnections(for agentId: String) async {
        loadSeq += 1
        let seq = loadSeq
        isLoading = true
        loadError = nil
        defer {
            if seq == loadSeq { isLoading = false }
        }
        do {
            let snap = try await hub.fetchConnections(for: agentId)
            guard seq == loadSeq else { return }
            itemsByAgent[agentId] = snap.items ?? []
        } catch {
            guard seq == loadSeq else { return }
            loadError = error.localizedDescription
        }
    }

    private func updatePermission(item: ConnectionDirectoryItem, to perm: ConnectionPermission) async {
        guard !pendingIds.contains(item.id) else { return }
        let targetAgent = effectiveAgentId
        pendingIds.insert(item.id)
        loadError = nil
        defer { pendingIds.remove(item.id) }
        do {
            let snap = try await hub.configureConnection(
                item.id,
                payload: ["enabled": perm != .off, "permission": perm.rawValue],
                for: targetAgent
            )
            if let nextItems = snap.items {
                itemsByAgent[targetAgent] = nextItems
            }
        } catch {
            if targetAgent == effectiveAgentId {
                loadError = error.localizedDescription
            }
        }
    }
}

private struct ConnectionDetailSheet: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.dismiss) private var dismiss

    let item: ConnectionDirectoryItem
    let agentId: String
    let onSaved: (ConnectionsSnapshot) -> Void

    @State private var permission: ConnectionPermission
    @State private var bskyHandle: String
    @State private var bskyAppPassword: String = ""
    @State private var hasSavedAppPassword: Bool
    @State private var bskyPdsUrl: String
    @State private var totemUrl: String
    @State private var totemToken: String = ""
    @State private var hasSavedTotemToken: Bool
    @State private var totemArrivalScene: String
    @State private var wizBulbIps: String
    @State private var cameraEnabled: Bool
    @State private var intervalSecText: String
    @State private var allowLlmGlances: Bool
    @State private var micEnabled: Bool

    @State private var isSaving = false
    @State private var didSave = false
    @State private var isTesting = false
    @State private var testResult: ConnectionTestResponse?
    @State private var errorMessage: String?

    init(
        item: ConnectionDirectoryItem,
        agentId: String,
        onSaved: @escaping (ConnectionsSnapshot) -> Void
    ) {
        self.item = item
        self.agentId = agentId
        self.onSaved = onSaved
        let f = item.fields
        _permission = State(initialValue: item.activePermission)
        _bskyHandle = State(initialValue: f?.bskyHandle ?? "")
        _hasSavedAppPassword = State(initialValue: f?.hasAppPassword == true)
        _bskyPdsUrl = State(initialValue: (f?.bskyPdsUrl?.isEmpty == false ? f?.bskyPdsUrl : nil) ?? "https://bsky.social")
        _totemUrl = State(initialValue: f?.totemUrl ?? "")
        _hasSavedTotemToken = State(initialValue: f?.hasTotemToken == true)
        _totemArrivalScene = State(initialValue: f?.totemArrivalScene ?? "")
        _wizBulbIps = State(initialValue: f?.wizBulbIps ?? "")
        _cameraEnabled = State(initialValue: f?.cameraEnabled ?? false)
        _intervalSecText = State(initialValue: "\(f?.intervalSec ?? 300)")
        _allowLlmGlances = State(initialValue: f?.allowLlmGlances ?? false)
        _micEnabled = State(initialValue: f?.micEnabled ?? false)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("Access", selection: $permission) {
                        ForEach(item.permissionOptions) { opt in
                            Text(opt.fullLabel).tag(opt)
                        }
                    }
                    .onChange(of: permission) { _, next in
                        if next == .off {
                            cameraEnabled = false
                            micEnabled = false
                        }
                    }
                } footer: {
                    if !item.summary.isEmpty {
                        Text(item.summary)
                    }
                }

                if item.hasSetupFields {
                    setupFieldsSection
                }

                Section {
                    Button {
                        Task { await runTest() }
                    } label: {
                        HStack(spacing: 8) {
                            if isTesting {
                                ProgressView().controlSize(.small)
                            }
                            Text(isTesting ? "Testing…" : "Test Connection")
                        }
                    }
                    .disabled(isTesting || isSaving || !hub.isConnected)

                    if let res = testResult {
                        HStack(alignment: .top, spacing: 8) {
                            Image(systemName: res.ok ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                                .foregroundStyle(res.ok ? Color(hex: 0x10B981) : .orange)
                                .font(.subheadline)
                            Text(res.detail)
                                .font(.caption)
                                .foregroundStyle(res.ok ? SubcoreTheme.fg : .orange)
                        }
                    }

                    if let err = errorMessage {
                        Text(err)
                            .font(.caption)
                            .foregroundStyle(.orange)
                    }
                } footer: {
                    if !item.hasSetupFields && !item.statusDetail.isEmpty {
                        Text(item.statusDetail)
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(SubcoreTheme.canvas)
            .navigationTitle(item.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(didSave ? "Done" : "Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(isSaving ? "Saving…" : "Save") {
                        Task { await save() }
                    }
                    .disabled(isSaving || !hub.isConnected)
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
    }

    @ViewBuilder
    private var setupFieldsSection: some View {
        switch item.id {
        case "bluesky":
            Section("Credentials") {
                TextField("Handle (e.g. companion.bsky.social)", text: $bskyHandle)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()

                SecureField(
                    hasSavedAppPassword ? "App Password (saved)" : "App Password",
                    text: $bskyAppPassword
                )
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()

                TextField("PDS URL", text: $bskyPdsUrl)
                    .keyboardType(.URL)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
            }

        case "room_lights":
            Section("Bridge & Bulbs") {
                TextField("Smart Home Bridge URL", text: $totemUrl)
                    .keyboardType(.URL)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()

                SecureField(
                    hasSavedTotemToken ? "Bridge Token (saved)" : "Bridge Token (optional)",
                    text: $totemToken
                )
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()

                TextField("Arrival Scene (optional)", text: $totemArrivalScene)
                    .autocorrectionDisabled()

                TextField("WiZ Bulb IPs (comma-separated)", text: $wizBulbIps)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
            }

        case "ambient_vision":
            Section("Camera") {
                Toggle("Enable camera glances", isOn: $cameraEnabled)
                    .tint(SubcoreTheme.accent)
                    .onChange(of: cameraEnabled) { _, on in
                        if on && permission == .off { permission = .readOnly }
                    }

                HStack {
                    Text("Cadence (sec)")
                    Spacer()
                    TextField("300", text: $intervalSecText)
                        .keyboardType(.numberPad)
                        .multilineTextAlignment(.trailing)
                        .frame(width: 90)
                }

                Toggle("Allow LLM glances", isOn: $allowLlmGlances)
                    .tint(SubcoreTheme.accent)
            }

        case "ambient_soundscape":
            Section("Microphone") {
                Toggle("Enable room acoustic sensing", isOn: $micEnabled)
                    .tint(SubcoreTheme.accent)
                    .onChange(of: micEnabled) { _, on in
                        if on && permission == .off { permission = .readOnly }
                    }
            }

        default:
            EmptyView()
        }
    }

    private func buildPayload() -> [String: Any] {
        var payload: [String: Any] = [
            "enabled": permission != .off,
            "permission": permission.rawValue,
        ]
        switch item.id {
        case "bluesky":
            payload["bsky_handle"] = bskyHandle
            payload["bsky_app_password"] = bskyAppPassword
            payload["bsky_pds_url"] = bskyPdsUrl
        case "room_lights":
            payload["totem_url"] = totemUrl
            payload["totem_token"] = totemToken
            payload["totem_arrival_scene"] = totemArrivalScene
            payload["wiz_bulb_ips"] = wizBulbIps
        case "ambient_vision":
            payload["enabled"] = permission != .off && cameraEnabled
            if let parsed = Int(intervalSecText.trimmingCharacters(in: .whitespacesAndNewlines)), parsed >= 0 {
                payload["interval_sec"] = parsed
            }
            payload["allow_llm_glances"] = allowLlmGlances
        case "ambient_soundscape":
            payload["enabled"] = permission != .off && micEnabled
        default:
            break
        }
        return payload
    }

    private func save() async {
        isSaving = true
        errorMessage = nil
        defer { isSaving = false }
        do {
            let snap = try await hub.configureConnection(item.id, payload: buildPayload(), for: agentId)
            onSaved(snap)
            didSave = true
            if !bskyAppPassword.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                hasSavedAppPassword = true
            }
            if !totemToken.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                hasSavedTotemToken = true
            }
            bskyAppPassword = ""
            totemToken = ""
            if item.hasSetupFields && permission != .off {
                await runTest()
            } else {
                dismiss()
            }
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func runTest() async {
        isTesting = true
        errorMessage = nil
        defer { isTesting = false }
        do {
            testResult = try await hub.testConnection(item.id, for: agentId)
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}
