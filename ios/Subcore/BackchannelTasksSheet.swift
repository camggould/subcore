import SwiftUI

struct BackchannelTasksSheet: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.dismiss) private var dismiss
    let roomName: String

    private static let defaultVisibleLimit = 5
    @State private var tab = 0
    @State private var showAll = false
    @State private var draftTitle = ""
    @State private var draftPriority = "normal"
    @State private var draftAssigneeId = ""
    @State private var feedback: String?
    @State private var isMutating = false

    private var openTasks: [BackchannelTaskItem] { hub.backchannelTasks.filter { !$0.isDone } }
    private var doneTasks: [BackchannelTaskItem] { hub.backchannelTasks.filter(\.isDone) }
    private var currentItems: [BackchannelTaskItem] { tab == 0 ? openTasks : doneTasks }

    private var unlinkedLiveParticipants: [BackchannelParticipant] {
        guard tab == 0 else { return [] }
        let shownIds = Set(openTasks.compactMap { task -> String? in
            guard task.studioLive == true || task.executionState == "running" else { return nil }
            let id = (task.liveWork?.agentId ?? task.execution?.agentId ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            return id.isEmpty ? nil : id.lowercased()
        })
        return hub.backchannelParticipants.filter { p in
            p.studio?.active == true && !shownIds.contains(p.id.trimmingCharacters(in: .whitespacesAndNewlines).lowercased())
        }
    }

    private var assigneeChoices: [(id: String, name: String)] {
        var seen = Set<String>()
        var out: [(String, String)] = []
        for p in hub.backchannelParticipants where !p.id.isEmpty && seen.insert(p.id).inserted { out.append((p.id, p.name)) }
        if seen.insert("user").inserted { out.append(("user", "You")) }
        return out
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 10) {
                Picker("Filter", selection: $tab) {
                    Text(openTasks.isEmpty ? "Open" : "Open (\(openTasks.count))").tag(0)
                    Text(doneTasks.isEmpty ? "Done" : "Done (\(doneTasks.count))").tag(1)
                }
                .pickerStyle(.segmented)
                .padding(.horizontal, 16)
                .onChange(of: tab) { _, _ in showAll = false }

                addTaskBar.padding(.horizontal, 16)

                if let feedback, !feedback.isEmpty {
                    Text(feedback).font(.caption).foregroundStyle(Color(hex: 0xFB7185))
                        .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 18)
                }

                if currentItems.isEmpty && unlinkedLiveParticipants.isEmpty {
                    ContentUnavailableView(tab == 0 ? "No open tasks" : "No completed tasks", systemImage: tab == 0 ? "checklist" : "checkmark.circle")
                } else {
                    let visible = showAll ? currentItems : Array(currentItems.prefix(Self.defaultVisibleLimit))
                    let remaining = currentItems.count - visible.count
                    List {
                        ForEach(visible) { task in
                            taskRow(task)
                                .listRowBackground(SubcoreTheme.canvas)
                                .listRowSeparatorTint(SubcoreTheme.hairline)
                                .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                                    Button(role: .destructive) { runMutation { await hub.deleteBackchannelTask(id: task.id) } } label: {
                                        Label("Delete", systemImage: "trash")
                                    }
                                }
                        }
                        if remaining > 0 {
                            Button("Load more (\(remaining))") { showAll = true }
                                .font(.subheadline.weight(.medium)).foregroundStyle(SubcoreTheme.secondary)
                                .frame(maxWidth: .infinity, alignment: .center).listRowBackground(SubcoreTheme.canvas)
                        }
                        ForEach(unlinkedLiveParticipants) { participant in
                            unlinkedLiveRow(participant)
                                .listRowBackground(SubcoreTheme.canvas)
                                .listRowSeparatorTint(SubcoreTheme.hairline)
                        }
                    }
                    .listStyle(.plain).scrollContentBackground(.hidden)
                }
            }
            .padding(.top, 8)
            .background(SubcoreTheme.canvas.ignoresSafeArea())
            .navigationTitle("\(roomName) Tasks")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if tab == 1 && !doneTasks.isEmpty {
                    ToolbarItem(placement: .topBarLeading) {
                        Button("Clear done", role: .destructive) { runMutation { await hub.clearDoneBackchannelTasks() } }.disabled(isMutating)
                    }
                }
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
        }
    }

    private var addTaskBar: some View {
        let canAdd = !draftTitle.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return VStack(spacing: 8) {
            HStack(spacing: 8) {
                TextField("Add a task…", text: $draftTitle)
                    .font(.subheadline).padding(.horizontal, 12).padding(.vertical, 9)
                    .background(SubcoreTheme.elevated, in: RoundedRectangle(cornerRadius: 11, style: .continuous))
                    .submitLabel(.done).onSubmit(addTask)
                Button(action: addTask) {
                    Image(systemName: "plus").font(.system(size: 14, weight: .bold)).foregroundStyle(.white)
                        .frame(width: 34, height: 34)
                        .background(canAdd ? SubcoreTheme.accent : SubcoreTheme.faint, in: Circle())
                }
                .disabled(isMutating || !canAdd).accessibilityLabel("Add task")
            }

            HStack(spacing: 8) {
                let high = draftPriority == "high"
                Button { draftPriority = high ? "normal" : "high" } label: {
                    Text(high ? "High" : "Normal")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(high ? Color(hex: 0xF59E0B) : SubcoreTheme.secondary)
                        .padding(.horizontal, 10).padding(.vertical, 5)
                        .background(high ? Color(hex: 0xF59E0B).opacity(0.14) : SubcoreTheme.chipFill, in: Capsule())
                        .overlay(Capsule().stroke(high ? Color(hex: 0xF59E0B).opacity(0.4) : SubcoreTheme.chipStroke, lineWidth: 1))
                }
                .buttonStyle(.plain)

                Menu {
                    Button("Unassigned") { draftAssigneeId = "" }
                    ForEach(assigneeChoices, id: \.id) { choice in Button(choice.name) { draftAssigneeId = choice.id } }
                } label: {
                    let label = assigneeChoices.first(where: { $0.id == draftAssigneeId })?.name ?? "Unassigned"
                    HStack(spacing: 4) { Image(systemName: "person"); Text(label) }
                        .font(.caption.weight(.medium)).foregroundStyle(SubcoreTheme.secondary)
                        .padding(.horizontal, 10).padding(.vertical, 5)
                        .background(SubcoreTheme.chipFill, in: Capsule())
                        .overlay(Capsule().stroke(SubcoreTheme.chipStroke, lineWidth: 1))
                }
                Spacer()
            }
        }
    }

    private func taskRow(_ task: BackchannelTaskItem) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Button {
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                let next = task.nextStatus
                if next == "active" && (task.assigneeId?.isEmpty ?? true) { feedback = "Assign an owner before starting this task."; return }
                runMutation { await hub.updateBackchannelTask(id: task.id, status: next) }
            } label: {
                Image(systemName: statusIcon(task.status)).font(.system(size: 18, weight: .medium)).foregroundStyle(statusTint(task.status)).padding(.top, 1)
            }
            .buttonStyle(.plain).accessibilityLabel("Change status of \(task.title)")

            VStack(alignment: .leading, spacing: 4) {
                Text(task.title).font(.subheadline.weight(.medium)).foregroundStyle(task.isDone ? SubcoreTheme.faint : SubcoreTheme.fg).strikethrough(task.isDone)
                HStack(spacing: 6) {
                    if task.isHighPriority { badge("High", tint: Color(hex: 0xF59E0B)) }
                    if task.studioLive == true || task.executionState == "running" {
                        badge(liveStudioBadgeLabel(task), tint: Color(hex: 0x38BDF8))
                    }
                    else if task.isStaleClaim == true || task.executionState == "stale_claim" { badge("Stale · \(task.staleMinutes.map { "\($0)m" } ?? "15m+")", tint: Color(hex: 0xF59E0B)) }
                    else if task.executionState == "checkpointed" { badge("Paused", tint: SubcoreTheme.secondary) }
                    else if task.executionState == "halted" { badge("Halted", tint: Color(hex: 0xFB7185)) }
                    if let raw = task.prUrl, let url = URL(string: raw), raw.hasPrefix("http") {
                        Link(prLabel(raw), destination: url).font(.caption2.weight(.semibold)).foregroundStyle(Color(hex: 0x34D399))
                            .padding(.horizontal, 6).padding(.vertical, 2).background(Color(hex: 0x34D399).opacity(0.14), in: Capsule())
                    }
                }
                if let phase = livePhaseLine(task) {
                    Text(phase).font(.caption).foregroundStyle(Color(hex: 0x38BDF8)).lineLimit(1)
                } else if let note = task.note, !note.isEmpty {
                    Text(note).font(.caption).foregroundStyle(SubcoreTheme.secondary).lineLimit(2)
                }
            }
            Spacer(minLength: 4)

            Menu {
                Button(task.isHighPriority ? "Set Normal Priority" : "Set High Priority") {
                    runMutation { await hub.updateBackchannelTask(id: task.id, priority: task.isHighPriority ? "normal" : "high") }
                }
                Section("Assignee") {
                    Button("Unassigned") { runMutation { await hub.updateBackchannelTask(id: task.id, clearAssignee: true) } }
                    ForEach(assigneeChoices, id: \.id) { choice in
                        Button(choice.name) { runMutation { await hub.updateBackchannelTask(id: task.id, assigneeId: choice.id) } }
                    }
                }
            } label: {
                Text(task.assigneeName?.isEmpty == false ? task.assigneeName! : "Assign")
                    .font(.caption2.weight(.medium)).foregroundStyle(task.assigneeId == nil ? SubcoreTheme.faint : SubcoreTheme.secondary)
                    .padding(.horizontal, 8).padding(.vertical, 4)
                    .background(SubcoreTheme.chipFill, in: Capsule())
                    .overlay(Capsule().stroke(SubcoreTheme.chipStroke, lineWidth: 1))
            }
        }
        .padding(.vertical, 3)
    }

    private func addTask() {
        let title = draftTitle.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty else { return }
        let priority = draftPriority
        let assignee = draftAssigneeId.isEmpty ? nil : draftAssigneeId
        draftTitle = ""; draftPriority = "normal"; tab = 0
        runMutation { await hub.createBackchannelTask(title: title, priority: priority, assigneeId: assignee) }
    }

    private func runMutation(_ op: @escaping () async -> String?) {
        feedback = nil; isMutating = true
        Task { defer { isMutating = false }; if let err = await op() { feedback = err } }
    }

    private func badge(_ text: String, tint: Color) -> some View {
        Text(text).font(.caption2.weight(.semibold)).foregroundStyle(tint)
            .padding(.horizontal, 6).padding(.vertical, 2).background(tint.opacity(0.14), in: Capsule())
    }

    private func unlinkedLiveRow(_ participant: BackchannelParticipant) -> some View {
        let studio = participant.studio
        let stepLabel = (studio.map { $0.step > 0 && $0.maxSteps > 0 ? "Studio \($0.step)/\($0.maxSteps)" : "Studio" }) ?? "Studio"
        let detail = [studio?.phase, studio?.lastNote, studio?.title]
            .compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
            .first(where: { !$0.isEmpty }) ?? "Working"
        return HStack(spacing: 8) {
            Text(participant.name).font(.subheadline.weight(.medium)).foregroundStyle(SubcoreTheme.fg).lineLimit(1)
            Text(detail).font(.caption).foregroundStyle(Color(hex: 0x38BDF8)).lineLimit(1)
            Spacer(minLength: 4)
            badge(stepLabel, tint: Color(hex: 0x38BDF8))
        }
        .padding(.vertical, 2)
    }

    private func liveStudioBadgeLabel(_ task: BackchannelTaskItem) -> String {
        if let step = task.liveWork?.step, let maxSteps = task.liveWork?.maxSteps, step > 0, maxSteps > 0 {
            return "Studio \(step)/\(maxSteps)"
        }
        return "Studio"
    }

    private func livePhaseLine(_ task: BackchannelTaskItem) -> String? {
        guard task.studioLive == true || task.executionState == "running" else { return nil }
        guard let raw = task.liveWork?.phase?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else { return nil }
        if raw.caseInsensitiveCompare(task.title.trimmingCharacters(in: .whitespacesAndNewlines)) == .orderedSame { return nil }
        return raw
    }

    private func statusIcon(_ s: String) -> String { s == "active" ? "record.circle" : (s == "done" ? "checkmark.circle.fill" : "circle.dashed") }
    private func statusTint(_ s: String) -> Color { s == "active" ? Color(hex: 0x38BDF8) : (s == "done" ? Color(hex: 0x34D399) : SubcoreTheme.secondary) }
    private func prLabel(_ url: String) -> String {
        let clean = url.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        if let last = clean.split(separator: "/").last, Int(last) != nil { return "PR #\(last)" }
        return "PR"
    }
}
