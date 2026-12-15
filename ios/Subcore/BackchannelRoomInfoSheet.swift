import SwiftUI

struct BackchannelRoomInfoSheet: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.dismiss) private var dismiss

    let roomId: String
    let activeWork: [BackchannelActiveWorkItem]
    let onInspectStudio: (BackchannelParticipant) -> Void
    let onInsertMention: (String) -> Void
    let onDeletedRoom: () -> Void

    @State private var draftName: String = ""
    @State private var initialName: String = ""
    @State private var selectedMemberIds: Set<String> = []
    @State private var initialMemberIds: Set<String> = []
    @State private var didSeedInitial = false

    @State private var isSaving = false
    @State private var isClearing = false
    @State private var isDeleting = false
    @State private var isRenamingMember = false

    @State private var showClearConfirm = false
    @State private var showDeleteConfirm = false
    @State private var renamingAgent: MemberOption?
    @State private var memberRenameDraft: String = ""
    @State private var errorMessage: String?

    private struct MemberOption: Identifiable, Equatable {
        let id: String
        let name: String
        let accent: String
        let avatarUrl: String?
    }

    private var availableAgents: [MemberOption] {
        if !hub.inboxDms.isEmpty {
            return hub.inboxDms.map {
                MemberOption(
                    id: $0.agentId,
                    name: $0.name.isEmpty ? $0.agentId : $0.name,
                    accent: $0.accent,
                    avatarUrl: $0.avatarUrl
                )
            }
        }
        return hub.backchannelParticipants.map {
            MemberOption(
                id: $0.id,
                name: $0.name.isEmpty ? $0.id : $0.name,
                accent: $0.accent ?? "#38bdf8",
                avatarUrl: $0.avatarUrl
            )
        }
    }

    private var currentParticipantIds: Set<String> {
        Set(hub.backchannelParticipants.map(\.id))
    }

    private var trimmedDraftName: String {
        draftName.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var nameChanged: Bool {
        trimmedDraftName != initialName
    }

    private var membersChanged: Bool {
        selectedMemberIds != initialMemberIds
    }

    private var hasUnsavedChanges: Bool {
        didSeedInitial && (nameChanged || membersChanged)
    }

    private var canSave: Bool {
        hasUnsavedChanges && !trimmedDraftName.isEmpty && !isSaving
    }

    private var isDefaultRoom: Bool {
        roomId == "general"
    }

    var body: some View {
        NavigationStack {
            Form {
                roomNameSection
                if !activeWork.isEmpty {
                    activeWorkSection
                }
                membersSection
                behaviorSection
                actionsSection
                if let errorMessage, !errorMessage.isEmpty {
                    Section {
                        Text(errorMessage)
                            .font(.caption)
                            .foregroundStyle(Color(hex: 0xFB7185))
                    }
                    .listRowBackground(Color.clear)
                }
            }
            .scrollContentBackground(.hidden)
            .background(SubcoreTheme.canvas)
            .navigationTitle("Room Info")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if hasUnsavedChanges {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Cancel") { dismiss() }
                            .disabled(isSaving)
                    }
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Save", action: saveRoomChanges)
                            .fontWeight(.semibold)
                            .disabled(!canSave)
                    }
                } else {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Done") { dismiss() }
                    }
                }
            }
            .onAppear(perform: seedInitialStateIfNeeded)
            .task {
                if hub.inboxDms.isEmpty {
                    await hub.refreshInbox()
                }
                seedInitialStateIfNeeded()
            }
            .alert("Clear history?", isPresented: $showClearConfirm) {
                Button("Cancel", role: .cancel) {}
                Button("Clear", role: .destructive, action: clearHistory)
            } message: {
                Text("Removes all messages in \(hub.roomName(for: roomId)).")
            }
            .alert("Delete \(hub.roomName(for: roomId))?", isPresented: $showDeleteConfirm) {
                Button("Cancel", role: .cancel) {}
                Button("Delete", role: .destructive, action: deleteRoom)
            } message: {
                Text("Deletes this room and its message history.")
            }
            .alert(
                "Rename \(renamingAgent?.name ?? "Member")",
                isPresented: Binding(
                    get: { renamingAgent != nil },
                    set: { if !$0 { renamingAgent = nil } }
                )
            ) {
                TextField("Name", text: $memberRenameDraft)
                    .textInputAutocapitalization(.words)
                Button("Cancel", role: .cancel) { renamingAgent = nil }
                Button("Save", action: submitMemberRename)
                    .disabled(isRenamingMember || memberRenameDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
    }

    private var roomNameSection: some View {
        Section("Room Name") {
            HStack(spacing: 8) {
                TextField("Room name", text: $draftName)
                    .textInputAutocapitalization(.words)
                    .submitLabel(.done)
                    .foregroundStyle(SubcoreTheme.fg)
                    .onSubmit {
                        if canSave { saveRoomChanges() }
                    }
                    .onChange(of: draftName) { _, next in
                        if next.count > 64 {
                            draftName = String(next.prefix(64))
                        }
                    }
                if !draftName.isEmpty {
                    Button {
                        draftName = ""
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.system(size: 15))
                            .foregroundStyle(SubcoreTheme.faint)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Clear room name")
                }
            }
            .listRowBackground(SubcoreTheme.card)
        }
    }

    private var activeWorkSection: some View {
        Section("Working Now") {
            ForEach(activeWork) { item in
                let accent = Color(hexString: item.accentHex)
                let avURL = item.avatarPath.flatMap { hub.resolvedAssetURL($0, ownerAgentId: item.id) }
                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    onInspectStudio(item.participant)
                } label: {
                    HStack(spacing: 10) {
                        AgentAvatarView(url: avURL, fallbackTint: accent, size: 30)
                            .overlay(Circle().stroke(accent.opacity(0.8), lineWidth: 1.5))
                        VStack(alignment: .leading, spacing: 2) {
                            Text(item.name)
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(accent)
                                .lineLimit(1)
                            Text(item.summary)
                                .font(.caption)
                                .foregroundStyle(SubcoreTheme.secondary)
                                .lineLimit(2)
                        }
                        Spacer(minLength: 6)
                        if let step = item.stepBadge {
                            Text(step)
                                .font(.caption2.monospacedDigit())
                                .foregroundStyle(SubcoreTheme.secondary)
                        }
                        Image(systemName: "chevron.right")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(SubcoreTheme.faint)
                    }
                }
                .buttonStyle(.plain)
                .listRowBackground(SubcoreTheme.card)
            }
        }
    }

    private var membersSection: some View {
        Section {
            ForEach(availableAgents) { agent in
                let picked = selectedMemberIds.contains(agent.id)
                let accent = Color(hexString: agent.accent)
                let avURL = agent.avatarUrl.flatMap { hub.resolvedAssetURL($0, ownerAgentId: agent.id) }
                let inRoom = currentParticipantIds.contains(agent.id)

                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    if picked {
                        selectedMemberIds.remove(agent.id)
                    } else {
                        selectedMemberIds.insert(agent.id)
                    }
                } label: {
                    HStack(spacing: 10) {
                        AgentAvatarView(url: avURL, fallbackTint: accent, size: 30)
                        Text(agent.name)
                            .font(.subheadline.weight(.medium))
                            .foregroundStyle(SubcoreTheme.fg)
                            .lineLimit(1)
                        Spacer(minLength: 8)
                        if picked {
                            Image(systemName: "checkmark")
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(SubcoreTheme.accent)
                        }
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .listRowBackground(SubcoreTheme.card)
                .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                    Button {
                        beginMemberRename(agent)
                    } label: {
                        Label("Rename", systemImage: "pencil")
                    }
                    .tint(SubcoreTheme.accent)
                }
                .contextMenu {
                    if inRoom {
                        Button {
                            UIImpactFeedbackGenerator(style: .light).impactOccurred()
                            onInsertMention(agent.name)
                        } label: {
                            Label("Mention @\(agent.name)", systemImage: "at")
                        }
                    }
                    Button {
                        beginMemberRename(agent)
                    } label: {
                        Label("Rename", systemImage: "pencil")
                    }
                }
            }
        } header: {
            HStack {
                Text("Members")
                Spacer()
                Text(selectedMemberIds.isEmpty ? "All agents" : "\(selectedMemberIds.count) selected")
                    .font(.caption)
                    .foregroundStyle(SubcoreTheme.secondary)
                    .textCase(nil)
            }
        } footer: {
            Text("Leave unchecked for all agents. Swipe or hold a member to rename.")
        }
    }

    private var behaviorSection: some View {
        Section {
            Toggle(isOn: Binding(
                get: { hub.backchannelAutoReply },
                set: { next in
                    guard next != hub.backchannelAutoReply else { return }
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    Task { _ = await hub.updateRoom(roomId: roomId, autoReply: next) }
                }
            )) {
                Text("Auto-reply")
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(SubcoreTheme.fg)
            }
            .tint(SubcoreTheme.accent)
            .listRowBackground(SubcoreTheme.card)
        }
    }

    private var actionsSection: some View {
        Section {
            Button(role: .destructive) {
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                showClearConfirm = true
            } label: {
                HStack {
                    Text(isClearing ? "Clearing…" : "Clear history")
                    if isClearing {
                        Spacer()
                        ProgressView().controlSize(.small)
                    }
                }
            }
            .disabled(isClearing || isDeleting)
            .listRowBackground(SubcoreTheme.card)

            if !isDefaultRoom {
                Button(role: .destructive) {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    showDeleteConfirm = true
                } label: {
                    HStack {
                        Text(isDeleting ? "Deleting…" : "Delete room")
                        if isDeleting {
                            Spacer()
                            ProgressView().controlSize(.small)
                        }
                    }
                }
                .disabled(isClearing || isDeleting)
                .listRowBackground(SubcoreTheme.card)
            }
        }
    }

    private func seedInitialStateIfNeeded() {
        guard !didSeedInitial else { return }
        let resolvedName = hub.roomName(for: roomId)
        let memberList: [String]
        if hub.activeRoomMeta?.id == roomId, let meta = hub.activeRoomMeta {
            memberList = meta.memberIds
        } else if let summary = hub.roomSummary(for: roomId) {
            memberList = summary.memberIds
        } else {
            memberList = []
        }
        draftName = resolvedName
        initialName = resolvedName
        selectedMemberIds = Set(memberList)
        initialMemberIds = Set(memberList)
        didSeedInitial = true
    }

    private func beginMemberRename(_ agent: MemberOption) {
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        errorMessage = nil
        memberRenameDraft = agent.name
        renamingAgent = agent
    }

    private func saveRoomChanges() {
        let cleanName = String(trimmedDraftName.prefix(64))
        guard !cleanName.isEmpty, !isSaving else { return }
        isSaving = true
        errorMessage = nil
        let knownOrder = availableAgents.map(\.id)
        var orderedIds = knownOrder.filter { selectedMemberIds.contains($0) }
        for extra in selectedMemberIds.sorted() where !orderedIds.contains(extra) {
            orderedIds.append(extra)
        }
        let sendName = nameChanged ? cleanName : nil
        let sendMembers = membersChanged ? orderedIds : nil
        Task {
            defer { isSaving = false }
            let ok = await hub.updateRoom(roomId: roomId, name: sendName, memberIds: sendMembers)
            if ok {
                hub.flashStatus("Room updated")
                dismiss()
            } else {
                errorMessage = "Could not save room changes."
            }
        }
    }

    private func submitMemberRename() {
        guard let target = renamingAgent, !isRenamingMember else { return }
        let clean = String(memberRenameDraft.trimmingCharacters(in: .whitespacesAndNewlines).prefix(40))
        guard !clean.isEmpty else { return }
        if clean == target.name {
            renamingAgent = nil
            return
        }
        isRenamingMember = true
        errorMessage = nil
        Task {
            defer { isRenamingMember = false }
            let ok = await hub.updateAgent(id: target.id, name: clean)
            renamingAgent = nil
            if ok {
                hub.flashStatus("Renamed to \(clean)")
            } else {
                errorMessage = "Could not rename \(target.name)."
            }
        }
    }

    private func clearHistory() {
        guard !isClearing else { return }
        isClearing = true
        errorMessage = nil
        Task {
            defer { isClearing = false }
            if await hub.clearRoomHistory(roomId: roomId) {
                hub.flashStatus("History cleared")
                dismiss()
            } else {
                errorMessage = "Could not clear room history."
            }
        }
    }

    private func deleteRoom() {
        guard !isDeleting, !isDefaultRoom else { return }
        isDeleting = true
        errorMessage = nil
        Task {
            defer { isDeleting = false }
            if await hub.deleteRoom(roomId: roomId) {
                hub.flashStatus("Room deleted")
                onDeletedRoom()
            } else {
                errorMessage = "Could not delete room."
            }
        }
    }
}
