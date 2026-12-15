import SwiftUI
import UIKit

/// Shared chat composer pill used by both 1-on-1 DM `ChatView` and `BackchannelRoomView`.
/// Backed by a dedicated `UITextView` so the input:
///  1. Grows dynamically line-by-line from 1 up to `maxLines` (8) lines, then scrolls internally.
///  2. Commits pending marked/dictated text before sending and reliably clears UIKit's
///     marked-text & live-dictation buffers so sent text never reappears after Send.
struct SubcoreComposerPill<Leading: View, IdleTrailing: View>: View {
    let placeholder: String
    @Binding var draft: String
    @Binding var isFocused: Bool
    let canSend: Bool
    let accentColor: Color
    let textScale: Double
    var maxLines: Int = 8
    var isHighlighted: Bool = false
    var mentionParticipants: [MentionParticipant] = []
    let onSubmit: () -> Void
    @ViewBuilder let leading: () -> Leading
    @ViewBuilder let idleTrailing: () -> IdleTrailing

    @State private var bridge = ComposerTextBridge()

    private var fontSize: CGFloat {
        15.5 * min(1.22, max(0.85, textScale))
    }

    var body: some View {
        HStack(alignment: .bottom, spacing: 8) {
            leading()

            GrowingComposerTextView(
                placeholder: placeholder,
                text: $draft,
                isFocused: $isFocused,
                fontSize: fontSize,
                maxLines: maxLines,
                accentColor: accentColor,
                mentionParticipants: mentionParticipants,
                bridge: bridge,
                onCommandReturn: triggerSubmit
            )
            .padding(.leading, Leading.self == EmptyView.self ? 6 : 0)
            .frame(maxWidth: .infinity)

            if !canSend && IdleTrailing.self != EmptyView.self {
                idleTrailing()
            } else {
                Button(action: triggerSubmit) {
                    Image(systemName: "arrow.up")
                        .font(.system(size: 14.5, weight: .bold))
                        .foregroundStyle(canSend ? accentColor.contrastingForeground : SubcoreTheme.secondary)
                        .frame(width: 34, height: 34)
                        .background(canSend ? accentColor : SubcoreTheme.elevated, in: Circle())
                }
                .disabled(!canSend)
                .accessibilityLabel("Send message")
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .background(SubcoreTheme.composerSurface, in: RoundedRectangle(cornerRadius: 24, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 24, style: .continuous)
                .stroke(isHighlighted ? accentColor.opacity(0.45) : SubcoreTheme.chipStroke, lineWidth: 1)
        )
        .shadow(color: SubcoreTheme.floatingShadow, radius: 14, y: 6)
    }

    /// Synchronously commits any pending dictation/IME marked text before `onSubmit()`,
    /// then hard-clears the underlying `UITextView` if `onSubmit()` consumed the draft.
    private func triggerSubmit() {
        guard canSend else { return }
        let prep = bridge.prepareForSubmit()
        if let liveText = prep.liveText, liveText != draft {
            draft = liveText
        }
        onSubmit()
        if draft.isEmpty {
            bridge.clearAfterSend(hadDictationOrMarkedText: prep.hadDictationOrMarkedText) {
                if !draft.isEmpty { draft = "" }
            }
            if prep.hadDictationOrMarkedText && isFocused {
                isFocused = false
            }
        }
    }
}

/// Lightweight imperative handle bridging `SubcoreComposerPill`'s Send tap directly to the live `UITextView`.
final class ComposerTextBridge {
    weak var textView: ComposerUITextView?

    struct SubmitPreparation {
        let liveText: String?
        let hadDictationOrMarkedText: Bool
    }

    func prepareForSubmit() -> SubmitPreparation {
        guard let tv = textView else {
            return SubmitPreparation(liveText: nil, hadDictationOrMarkedText: false)
        }
        let hadDictationOrMarked = tv.isDictationOrMarkedTextActive
        let liveText = tv.snapshotTextForSubmit()
        return SubmitPreparation(liveText: liveText, hadDictationOrMarkedText: hadDictationOrMarked)
    }

    func clearAfterSend(hadDictationOrMarkedText: Bool, ensureDraftCleared: @escaping () -> Void) {
        textView?.clearAfterSend(
            hadDictationOrMarkedText: hadDictationOrMarkedText,
            deferResign: false,
            onResurrectedTextCleared: ensureDraftCleared
        )
    }
}

/// UIKit-backed multiline text input with exact `sizeThatFits` growth (1...maxLines)
/// and deterministic marked-text / dictation clear semantics.
struct GrowingComposerTextView: UIViewRepresentable {
    let placeholder: String
    @Binding var text: String
    @Binding var isFocused: Bool
    let fontSize: CGFloat
    let maxLines: Int
    let accentColor: Color
    let mentionParticipants: [MentionParticipant]
    let bridge: ComposerTextBridge
    let onCommandReturn: () -> Void

    func makeCoordinator() -> Coordinator { Coordinator(parent: self) }

    func makeUIView(context: Context) -> ComposerUITextView {
        let tv = ComposerUITextView()
        tv.delegate = context.coordinator
        tv.configure(
            fontSize: fontSize,
            maxLines: maxLines,
            placeholder: placeholder,
            accentColor: accentColor,
            mentionParticipants: mentionParticipants
        )
        tv.onLiveTextMutation = { [weak coordinator = context.coordinator] newText in
            coordinator?.syncTextFromUIKit(newText)
        }
        tv.onCommandReturn = { [weak coordinator = context.coordinator] in
            coordinator?.parent.onCommandReturn()
        }
        bridge.textView = tv
        if !text.isEmpty { tv.setProgrammaticText(text) }
        return tv
    }

    func updateUIView(_ uiView: ComposerUITextView, context: Context) {
        context.coordinator.parent = self
        bridge.textView = uiView

        uiView.updateConfiguration(
            fontSize: fontSize,
            maxLines: maxLines,
            placeholder: placeholder,
            accentColor: accentColor,
            mentionParticipants: mentionParticipants
        )

        var didResignForClear = false
        if text.isEmpty {
            let hasVisibleUserText = !uiView.sanitizedText.isEmpty
            let hasStaleMarkedText = uiView.markedTextRange != nil && !uiView.isDictating && !context.coordinator.lastSyncedText.isEmpty
            if hasVisibleUserText || hasStaleMarkedText {
                let hadDictationOrMarked = uiView.isDictationOrMarkedTextActive
                uiView.clearAfterSend(
                    hadDictationOrMarkedText: hadDictationOrMarked,
                    deferResign: true,
                    onResurrectedTextCleared: { [weak coordinator = context.coordinator] in
                        coordinator?.clearDraftBindingIfNeeded()
                    }
                )
                context.coordinator.lastSyncedText = ""
                if hadDictationOrMarked {
                    didResignForClear = true
                    if isFocused {
                        context.coordinator.pendingFocusFromUIKit = false
                        DispatchQueue.main.async {
                            self.isFocused = false
                            context.coordinator.pendingFocusFromUIKit = nil
                        }
                    }
                }
            }
        } else if uiView.sanitizedText != text && uiView.markedTextRange == nil && !uiView.isProgrammaticClear {
            uiView.setProgrammaticText(text)
            context.coordinator.lastSyncedText = text
        }

        if !didResignForClear && context.coordinator.pendingFocusFromUIKit == nil {
            if isFocused && !uiView.isFirstResponder && uiView.window != nil {
                DispatchQueue.main.async {
                    if self.isFocused && !uiView.isFirstResponder && uiView.window != nil {
                        uiView.becomeFirstResponder()
                    }
                }
            } else if !isFocused && uiView.isFirstResponder {
                DispatchQueue.main.async {
                    if !self.isFocused && uiView.isFirstResponder {
                        uiView.resignFirstResponder()
                    }
                }
            }
        }
    }

    func sizeThatFits(
        _ proposal: ProposedViewSize,
        uiView: ComposerUITextView,
        context: Context
    ) -> CGSize? {
        let width: CGFloat
        if let proposed = proposal.width, proposed.isFinite, proposed > 1 {
            width = proposed
        } else if uiView.bounds.width > 1 {
            width = uiView.bounds.width
        } else {
            width = 240
        }
        return CGSize(width: width, height: uiView.measuredHeight(forWidth: width))
    }

    final class Coordinator: NSObject, UITextViewDelegate {
        var parent: GrowingComposerTextView
        var pendingFocusFromUIKit: Bool?
        var lastSyncedText: String = ""

        init(parent: GrowingComposerTextView) {
            self.parent = parent
            self.lastSyncedText = parent.text
        }

        func syncTextFromUIKit(_ newText: String) {
            lastSyncedText = newText
            if parent.text != newText { parent.text = newText }
        }

        func clearDraftBindingIfNeeded() {
            lastSyncedText = ""
            if !parent.text.isEmpty { parent.text = "" }
        }

        func textViewDidBeginEditing(_ textView: UITextView) {
            (textView as? ComposerUITextView)?.handleUserBeginEditing()
            if !parent.isFocused {
                pendingFocusFromUIKit = true
                DispatchQueue.main.async {
                    if self.pendingFocusFromUIKit == true {
                        self.parent.isFocused = true
                        self.pendingFocusFromUIKit = nil
                    }
                }
            }
        }

        func textViewDidEndEditing(_ textView: UITextView) {
            if (textView as? ComposerUITextView)?.isResigningForClear == true { return }
            if parent.isFocused {
                pendingFocusFromUIKit = false
                DispatchQueue.main.async {
                    if self.pendingFocusFromUIKit == false {
                        self.parent.isFocused = false
                        self.pendingFocusFromUIKit = nil
                    }
                }
            }
        }

        func textView(
            _ textView: UITextView,
            shouldChangeTextIn range: NSRange,
            replacementText text: String
        ) -> Bool {
            guard let composer = textView as? ComposerUITextView else { return true }
            if composer.isResigningForClear { return true }
            if composer.shouldSuppressUnfocusedMutation() { return false }
            composer.noteManualUserEdit()
            return true
        }

        func textViewDidChange(_ textView: UITextView) {
            guard let composer = textView as? ComposerUITextView else { return }
            if composer.isProgrammaticClear || composer.isResigningForClear { return }
            if composer.shouldSuppressUnfocusedMutation() {
                composer.forceEmptySilently()
                clearDraftBindingIfNeeded()
                return
            }
            syncTextFromUIKit(composer.sanitizedText)
            composer.applyMentionStylingIfNeeded()
            composer.handleContentSizeChange()
        }
    }
}

/// Custom `UITextView` subclass that cleanly measures 1...`maxLines` height, keeps a
/// pixel-aligned placeholder label, and intercepts dictation / marked-text lifecycle events
/// so post-send clears are deterministic even during active iOS live dictation.
final class ComposerUITextView: UITextView {
    private static let verticalInset: CGFloat = 7.5
    private static let minimumHeight: CGFloat = 34.0

    var maxLines: Int = 8
    var mentionParticipants: [MentionParticipant] = []
    var onLiveTextMutation: ((String) -> Void)?
    var onCommandReturn: (() -> Void)?

    private(set) var isProgrammaticClear: Bool = false
    private(set) var isResigningForClear: Bool = false
    private(set) var isDictating: Bool = false

    private var lastDictationEventTime: CFTimeInterval = 0
    private var suppressUnfocusedUntil: CFTimeInterval = 0
    private var clearEpoch: UInt64 = 0
    private var lastLayoutWidth: CGFloat = 0
    private var lastMentionStyleFingerprint: String = ""
    private var hasStyledMentions: Bool = false

    private let placeholderLabel = UILabel()
    private var inputModeObserver: NSObjectProtocol?

    /// Plain user text with UIKit's transient dictation placeholder character (`\u{FFFC}`) stripped.
    var sanitizedText: String {
        (text ?? "").replacingOccurrences(of: "\u{FFFC}", with: "")
    }

    var placeholderText: String {
        get { placeholderLabel.text ?? "" }
        set {
            placeholderLabel.text = newValue
            accessibilityHint = newValue
        }
    }

    var isDictationOrMarkedTextActive: Bool {
        if markedTextRange != nil || isDictating { return true }
        if (text ?? "").contains("\u{FFFC}") { return true }
        if textInputMode?.primaryLanguage == "dictation" { return true }
        let now = CACurrentMediaTime()
        return lastDictationEventTime > 0 && (now - lastDictationEventTime) < 2.5
    }

    override init(frame: CGRect, textContainer: NSTextContainer?) {
        super.init(frame: frame, textContainer: textContainer)
        commonInit()
    }

    required init?(coder: NSCoder) {
        super.init(coder: coder)
        commonInit()
    }

    deinit {
        if let observer = inputModeObserver {
            NotificationCenter.default.removeObserver(observer)
        }
    }

    private func commonInit() {
        backgroundColor = .clear
        isScrollEnabled = false
        showsVerticalScrollIndicator = true
        showsHorizontalScrollIndicator = false
        alwaysBounceVertical = false
        textContainer.lineFragmentPadding = 0
        textContainerInset = UIEdgeInsets(top: Self.verticalInset, left: 0, bottom: Self.verticalInset, right: 0)
        autocapitalizationType = .sentences
        autocorrectionType = .default
        smartDashesType = .default
        smartQuotesType = .default
        returnKeyType = .default
        adjustsFontForContentSizeCategory = false
        setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        setContentHuggingPriority(.defaultLow, for: .horizontal)
        setContentHuggingPriority(.required, for: .vertical)
        setContentCompressionResistancePriority(.required, for: .vertical)

        placeholderLabel.numberOfLines = 1
        placeholderLabel.lineBreakMode = .byTruncatingTail
        placeholderLabel.isUserInteractionEnabled = false
        placeholderLabel.textColor = UIColor(SubcoreTheme.secondary)
        addSubview(placeholderLabel)

        inputModeObserver = NotificationCenter.default.addObserver(
            forName: UITextInputMode.currentInputModeDidChangeNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            guard let self else { return }
            if self.textInputMode?.primaryLanguage == "dictation" {
                self.isDictating = true
                self.lastDictationEventTime = CACurrentMediaTime()
            } else if self.isDictating {
                self.isDictating = false
                self.lastDictationEventTime = CACurrentMediaTime()
            }
        }
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: ComposerUITextView, _) in
            self.lastMentionStyleFingerprint = ""
            self.applyMentionStylingIfNeeded(force: true)
        }
    }

    func configure(
        fontSize: CGFloat,
        maxLines: Int,
        placeholder: String,
        accentColor: Color,
        mentionParticipants: [MentionParticipant] = []
    ) {
        self.maxLines = max(1, maxLines)
        self.mentionParticipants = mentionParticipants
        let uiFont = UIFont.systemFont(ofSize: fontSize)
        font = uiFont
        textColor = UIColor(SubcoreTheme.fg)
        tintColor = UIColor(accentColor)
        placeholderLabel.font = uiFont
        placeholderLabel.textColor = UIColor(SubcoreTheme.secondary)
        placeholderText = placeholder
        resetTypingAttributes()
        updatePlaceholderVisibility()
    }

    func updateConfiguration(
        fontSize: CGFloat,
        maxLines: Int,
        placeholder: String,
        accentColor: Color,
        mentionParticipants: [MentionParticipant] = []
    ) {
        let clampedMax = max(1, maxLines)
        var needsLayout = false
        var needsRestyle = false
        if self.maxLines != clampedMax {
            self.maxLines = clampedMax
            needsLayout = true
        }
        if abs((font?.pointSize ?? 0) - fontSize) > 0.1 {
            let uiFont = UIFont.systemFont(ofSize: fontSize)
            font = uiFont
            placeholderLabel.font = uiFont
            needsLayout = true
            needsRestyle = true
        }
        if self.mentionParticipants != mentionParticipants {
            self.mentionParticipants = mentionParticipants
            needsRestyle = true
        }
        if placeholderText != placeholder { placeholderText = placeholder }
        textColor = UIColor(SubcoreTheme.fg)
        tintColor = UIColor(accentColor)
        placeholderLabel.textColor = UIColor(SubcoreTheme.secondary)
        if needsRestyle { applyMentionStylingIfNeeded(force: true) }
        if needsLayout { handleContentSizeChange() }
    }

    private func resetTypingAttributes() {
        let baseFont = font ?? UIFont.systemFont(ofSize: 15.5)
        typingAttributes = [
            .font: baseFont,
            .foregroundColor: UIColor(SubcoreTheme.fg),
        ]
    }

    func applyMentionStylingIfNeeded(force: Bool = false) {
        guard !isProgrammaticClear, !isResigningForClear, markedTextRange == nil else { return }
        let currentText = text ?? ""
        let fontSize = font?.pointSize ?? 15.5
        if currentText.isEmpty {
            lastMentionStyleFingerprint = ""
            hasStyledMentions = false
            resetTypingAttributes()
            return
        }
        if !force && !hasStyledMentions && (!currentText.contains("@") || mentionParticipants.isEmpty) {
            return
        }
        let partSig = MentionParticipant.signature(for: mentionParticipants)
        let styleTag = traitCollection.userInterfaceStyle == .light ? "L" : "D"
        let fp = "\(styleTag)|\(Int((fontSize * 10).rounded()))|\(partSig)|\(currentText)"
        if !force && fp == lastMentionStyleFingerprint { return }
        lastMentionStyleFingerprint = fp

        let savedSelection = selectedRange
        hasStyledMentions = MentionStyler.applyToComposerTextStorage(
            textStorage,
            fontSize: fontSize,
            participants: mentionParticipants,
            baseForeground: UIColor(SubcoreTheme.fg)
        )
        let maxLen = textStorage.length
        let clampedLoc = min(savedSelection.location, maxLen)
        let clampedLen = min(savedSelection.length, max(0, maxLen - clampedLoc))
        selectedRange = NSRange(location: clampedLoc, length: clampedLen)
        resetTypingAttributes()
    }

    override var keyCommands: [UIKeyCommand]? {
        let sendCmd = UIKeyCommand(input: "\r", modifierFlags: .command, action: #selector(handleCommandReturnKey))
        sendCmd.wantsPriorityOverSystemBehavior = true
        return [sendCmd]
    }

    @objc private func handleCommandReturnKey() { onCommandReturn?() }

    // MARK: - Sizing (1 ... maxLines dynamic growth, then internal scroll)

    var minContentHeight: CGFloat {
        let lineHeight = font?.lineHeight ?? 19.0
        return max(Self.minimumHeight, ceil(lineHeight + textContainerInset.top + textContainerInset.bottom))
    }

    var maxContentHeight: CGFloat {
        let lineHeight = font?.lineHeight ?? 19.0
        let lines = CGFloat(max(1, maxLines))
        return max(minContentHeight, ceil(lineHeight * lines + textContainerInset.top + textContainerInset.bottom))
    }

    func measuredHeight(forWidth width: CGFloat) -> CGFloat {
        guard width.isFinite, width > 1 else { return minContentHeight }
        if (text ?? "").isEmpty && markedTextRange == nil { return minContentHeight }
        let raw = sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
        guard raw.isFinite, raw > 0 else { return minContentHeight }
        return min(maxContentHeight, max(minContentHeight, ceil(raw)))
    }

    func handleContentSizeChange() {
        updatePlaceholderVisibility()
        invalidateIntrinsicContentSize()
        syncScrollability(forWidth: bounds.width, scrollCaretIntoView: true)
    }

    func syncScrollability(forWidth width: CGFloat, scrollCaretIntoView: Bool = false) {
        guard width.isFinite, width > 1 else { return }
        let rawHeight: CGFloat
        if (text ?? "").isEmpty && markedTextRange == nil {
            rawHeight = minContentHeight
        } else {
            rawHeight = sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
        }
        let shouldScroll = rawHeight.isFinite && rawHeight > (maxContentHeight + 1.0)
        if isScrollEnabled != shouldScroll { isScrollEnabled = shouldScroll }
        if shouldScroll {
            if scrollCaretIntoView { scrollRangeToVisible(selectedRange) }
        } else if contentOffset != .zero {
            setContentOffset(.zero, animated: false)
        }
    }

    override var intrinsicContentSize: CGSize {
        let width = bounds.width > 1 ? bounds.width : 240
        return CGSize(width: UIView.noIntrinsicMetric, height: measuredHeight(forWidth: width))
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let inset = textContainerInset
        placeholderLabel.frame = CGRect(
            x: inset.left,
            y: inset.top,
            width: max(0, bounds.width - inset.left - inset.right),
            height: ceil(placeholderLabel.font?.lineHeight ?? 19.0)
        )
        if abs(bounds.width - lastLayoutWidth) > 0.5 {
            lastLayoutWidth = bounds.width
            syncScrollability(forWidth: bounds.width, scrollCaretIntoView: false)
        }
    }

    func updatePlaceholderVisibility() {
        placeholderLabel.isHidden = !(text ?? "").isEmpty || markedTextRange != nil
    }

    // MARK: - Programmatic Text & Dictation-Safe Clear

    func setProgrammaticText(_ newText: String) {
        isProgrammaticClear = true
        unmarkText()
        text = newText
        selectedRange = NSRange(location: (newText as NSString).length, length: 0)
        isProgrammaticClear = false
        applyMentionStylingIfNeeded(force: true)
        handleContentSizeChange()
    }

    func snapshotTextForSubmit() -> String {
        sanitizedText
    }

    func clearAfterSend(
        hadDictationOrMarkedText: Bool,
        deferResign: Bool = false,
        onResurrectedTextCleared: (() -> Void)? = nil
    ) {
        clearEpoch &+= 1
        let epoch = clearEpoch
        let now = CACurrentMediaTime()

        suppressUnfocusedUntil = hadDictationOrMarkedText ? (now + 1.0) : 0
        isDictating = false
        lastDictationEventTime = 0

        let performResignAndClear: () -> Void = { [weak self] in
            guard let self, self.clearEpoch == epoch else { return }
            if hadDictationOrMarkedText && self.isFirstResponder {
                // Resign FIRST while textStorage is still intact so UIDictationController
                // can cleanly remove its placeholder / finalize against valid TextKit ranges.
                // `isResigningForClear` keeps teardown mutations out of SwiftUI's draft binding.
                self.isResigningForClear = true
                self.resignFirstResponder()
                self.isResigningForClear = false
            }
            self.forceEmptySilently()
            onResurrectedTextCleared?()
        }

        if hadDictationOrMarkedText && isFirstResponder && deferResign {
            DispatchQueue.main.async(execute: performResignAndClear)
        } else {
            performResignAndClear()
        }

        let verifyClear: () -> Void = { [weak self] in
            guard let self, self.clearEpoch == epoch else { return }
            if hadDictationOrMarkedText && self.isFirstResponder { return }
            if !(self.text ?? "").isEmpty || self.markedTextRange != nil {
                self.forceEmptySilently()
                onResurrectedTextCleared?()
            }
        }
        DispatchQueue.main.async(execute: verifyClear)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.18, execute: verifyClear)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.45, execute: verifyClear)
    }

    func forceEmptySilently() {
        isProgrammaticClear = true
        if markedTextRange != nil { unmarkText() }
        text = ""
        if markedTextRange != nil { unmarkText() }
        selectedRange = NSRange(location: 0, length: 0)
        isScrollEnabled = false
        setContentOffset(.zero, animated: false)
        isProgrammaticClear = false
        lastMentionStyleFingerprint = ""
        hasStyledMentions = false
        resetTypingAttributes()
        updatePlaceholderVisibility()
        invalidateIntrinsicContentSize()
    }

    func handleUserBeginEditing() {
        clearEpoch &+= 1
        suppressUnfocusedUntil = 0
    }

    func noteManualUserEdit() {
        clearEpoch &+= 1
        suppressUnfocusedUntil = 0
        if !isDictating && textInputMode?.primaryLanguage != "dictation" {
            lastDictationEventTime = 0
        }
    }

    func shouldSuppressUnfocusedMutation() -> Bool {
        !isFirstResponder && !isResigningForClear && CACurrentMediaTime() < suppressUnfocusedUntil
    }

    // MARK: - UITextInput Dictation & Marked-Text Overrides
    //
    // IMPORTANT: `UITextView` does NOT implement `@optional` `UITextInput` selectors
    // `insertDictationResult:`, `dictationRecordingDidEnd`, or `dictationRecognitionFailed`
    // at runtime (`UITextView.instancesRespond(to:) == false`).
    // - We intentionally do NOT override `insertDictationResult:` so UIKit delivers
    //   dictation via `UITextView`'s real `insertText:` / `setMarkedText:` / `replace:` path.
    // - For `dictationRecordingDidEnd` and `dictationRecognitionFailed`, only forward to
    //   `super` if `UITextView` actually implements the selector at runtime.

    override var insertDictationResultPlaceholder: Any {
        isDictating = true
        lastDictationEventTime = CACurrentMediaTime()
        return super.insertDictationResultPlaceholder
    }

    override func removeDictationResultPlaceholder(_ placeholder: Any, willInsertResult: Bool) {
        lastDictationEventTime = CACurrentMediaTime()
        super.removeDictationResultPlaceholder(placeholder, willInsertResult: willInsertResult)
    }

    override func dictationRecordingDidEnd() {
        isDictating = false
        lastDictationEventTime = CACurrentMediaTime()
        if UITextView.instancesRespond(to: #selector(UITextInput.dictationRecordingDidEnd)) {
            super.dictationRecordingDidEnd()
        }
    }

    override func dictationRecognitionFailed() {
        isDictating = false
        if UITextView.instancesRespond(to: #selector(UITextInput.dictationRecognitionFailed)) {
            super.dictationRecognitionFailed()
        }
    }

    override func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
        if shouldSuppressUnfocusedMutation() { return }
        super.setMarkedText(markedText, selectedRange: selectedRange)
        if !isProgrammaticClear && !isResigningForClear {
            onLiveTextMutation?(sanitizedText)
            handleContentSizeChange()
        }
    }

    override func insertText(_ text: String) {
        if shouldSuppressUnfocusedMutation() { return }
        super.insertText(text)
    }

    override func replace(_ range: UITextRange, withText text: String) {
        if shouldSuppressUnfocusedMutation() { return }
        super.replace(range, withText: text)
    }
}
