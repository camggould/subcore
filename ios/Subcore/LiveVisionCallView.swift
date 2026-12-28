import AVFoundation
import CoreImage
import CoreMotion
import Speech
import SwiftUI
import UIKit

struct LiveVisionCallView: View {
    @EnvironmentObject var hub: HubClient
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scenePhase

    var agentId: String? = nil
    let agentName: String
    let agentAvatarURL: URL?

    @StateObject private var controller = LiveVisionCallController()
    @State private var controlsVisible = true
    @State private var fadeTask: Task<Void, Never>?
    @State private var pipCorner: PiPCorner = .topTrailing
    @State private var pipDragOffset: CGSize = .zero

    private enum PiPCorner: CaseIterable { case topLeading, topTrailing, bottomLeading, bottomTrailing }

    var body: some View {
        GeometryReader { geo in
            ZStack {
                Color.black.ignoresSafeArea()

                if controller.isCameraRunning {
                    CameraPreviewGlassView(session: controller.captureSession)
                        .ignoresSafeArea()
                        .contentShape(Rectangle())
                        .onTapGesture { wakeControls() }
                    Color.white
                        .opacity(controller.snapshotFlash ? 0.34 : 0)
                        .ignoresSafeArea()
                        .allowsHitTesting(false)
                        .animation(.easeOut(duration: 0.22), value: controller.snapshotFlash)
                } else if let blockNotice = controller.blockNotice {
                    VStack(spacing: 14) {
                        Image(systemName: "video.slash.fill").font(.system(size: 32, weight: .medium)).foregroundStyle(.white.opacity(0.65))
                        Text(blockNotice).font(.subheadline.weight(.medium)).foregroundStyle(.white.opacity(0.82)).multilineTextAlignment(.center).padding(.horizontal, 36)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .contentShape(Rectangle())
                    .onTapGesture { wakeControls() }
                }

                CompanionPresenceTile(avatarURL: agentAvatarURL, fallbackTint: SubcoreTheme.accent, isPulsing: controller.isCompanionPulsing)
                    .accessibilityLabel(agentName)
                    .accessibilityHint(controller.isCompanionPulsing ? "Tap to interrupt" : "")
                    .onTapGesture {
                        wakeControls()
                        if controller.isCompanionPulsing { controller.interruptCompanion() }
                    }
                    .gesture(
                        DragGesture(coordinateSpace: .named("liveVisionGlass"))
                            .onChanged { value in pipDragOffset = value.translation; wakeControls() }
                            .onEnded { value in
                                let base = pipPosition(for: pipCorner, in: geo.size)
                                let target = CGPoint(x: base.x + value.predictedEndTranslation.width, y: base.y + value.predictedEndTranslation.height)
                                let snapped = nearestCorner(to: target, in: geo.size)
                                withAnimation(.spring(response: 0.34, dampingFraction: 0.82)) { pipCorner = snapped; pipDragOffset = .zero }
                            }
                    )
                    .position(pipPosition(for: pipCorner, in: geo.size))
                    .offset(pipDragOffset)

                VStack {
                    Spacer()
                    floatingCallBar
                        .opacity(controlsVisible ? 1.0 : 0.18)
                        .animation(.easeInOut(duration: 0.35), value: controlsVisible)
                        .padding(.bottom, max(24, geo.safeAreaInsets.bottom + 10))
                }
            }
            .coordinateSpace(name: "liveVisionGlass")
            .ignoresSafeArea(edges: .bottom)
        }
        .statusBarHidden(true)
        .onAppear {
            UIApplication.shared.isIdleTimerDisabled = true
            controller.startCall(hub: hub, agentId: agentId)
            wakeControls()
        }
        .onDisappear {
            UIApplication.shared.isIdleTimerDisabled = false
            fadeTask?.cancel()
            controller.endCall(hub: hub)
        }
        .onChange(of: scenePhase) { _, newPhase in
            if newPhase == .background || (newPhase != .active && !controller.isRequestingPermission) { endAndDismiss() }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.willResignActiveNotification)) { _ in
            if !controller.isRequestingPermission { endAndDismiss() }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.protectedDataWillBecomeUnavailableNotification)) { _ in endAndDismiss() }
    }

    private func pipPosition(for corner: PiPCorner, in size: CGSize) -> CGPoint {
        let marginX: CGFloat = 55
        let topY: CGFloat = 65
        let bottomY: CGFloat = max(topY + 120, size.height - 152)
        switch corner {
        case .topLeading: return CGPoint(x: marginX, y: topY)
        case .topTrailing: return CGPoint(x: size.width - marginX, y: topY)
        case .bottomLeading: return CGPoint(x: marginX, y: bottomY)
        case .bottomTrailing: return CGPoint(x: size.width - marginX, y: bottomY)
        }
    }

    private func nearestCorner(to point: CGPoint, in size: CGSize) -> PiPCorner {
        PiPCorner.allCases.min { a, b in
            let pa = pipPosition(for: a, in: size)
            let pb = pipPosition(for: b, in: size)
            return hypot(pa.x - point.x, pa.y - point.y) < hypot(pb.x - point.x, pb.y - point.y)
        } ?? .topTrailing
    }

    private var floatingCallBar: some View {
        HStack(spacing: 18) {
            callButton(systemName: "arrow.triangle.2.circlepath.camera.fill", fg: .white, bg: Color.white.opacity(0.16), label: "Flip camera") {
                wakeControls(); controller.flipCamera()
            }
            callButton(
                systemName: "camera.viewfinder",
                fg: controller.isTakingSnapshot ? .black : .white,
                bg: controller.isTakingSnapshot ? .white : Color.white.opacity(0.16),
                label: "Vision snapshot"
            ) {
                wakeControls(); controller.captureVisionSnapshot()
            }
            callButton(
                systemName: controller.isMuted ? "mic.slash.fill" : "mic.fill",
                fg: controller.isMuted ? .black : .white,
                bg: controller.isMuted ? .white : Color.white.opacity(0.16),
                label: controller.isMuted ? "Unmute microphone" : "Mute microphone"
            ) {
                wakeControls(); controller.toggleMute()
            }
            callButton(systemName: "phone.down.fill", fg: .white, bg: Color(hex: 0xEF4444), label: "End live call") { endAndDismiss() }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .background(.ultraThinMaterial, in: Capsule())
        .overlay(Capsule().stroke(Color.white.opacity(0.16), lineWidth: 0.9))
        .shadow(color: .black.opacity(0.45), radius: 20, y: 10)
    }

    private func callButton(systemName: String, fg: Color, bg: Color, label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: systemName).font(.system(size: 19, weight: .semibold)).foregroundStyle(fg)
                .frame(width: 52, height: 52).background(bg, in: Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }

    private func wakeControls() {
        controlsVisible = true
        fadeTask?.cancel()
        fadeTask = Task {
            try? await Task.sleep(for: .seconds(4))
            guard !Task.isCancelled else { return }
            await MainActor.run { controlsVisible = false }
        }
    }

    private func endAndDismiss() { fadeTask?.cancel(); controller.endCall(hub: hub); dismiss() }
}

private struct CompanionPresenceTile: View {
    let avatarURL: URL?
    let fallbackTint: Color
    let isPulsing: Bool

    @State private var loadedImage: UIImage?
    @State private var loadedURL: URL?
    @State private var pulseBreath = false

    var body: some View {
        let resolvedImage = AvatarImageLoader.cachedImage(for: avatarURL) ?? (loadedURL == avatarURL ? loadedImage : nil)
        ZStack {
            if let uiImage = resolvedImage {
                Image(uiImage: uiImage).resizable().scaledToFill()
            } else {
                ZStack {
                    Color(hex: 0x16161C)
                    Image(systemName: "brain.head.profile").font(.system(size: 28, weight: .semibold)).foregroundStyle(fallbackTint.opacity(0.9))
                }
            }
        }
        .frame(width: 78, height: 98)
        .clipShape(RoundedRectangle(cornerRadius: 20, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 20, style: .continuous).stroke(
                isPulsing ? Color.white.opacity(pulseBreath ? 0.92 : 0.35) : Color.white.opacity(0.22),
                lineWidth: isPulsing ? (pulseBreath ? 2.8 : 1.6) : 1.0
            )
        )
        .shadow(color: isPulsing ? Color.white.opacity(pulseBreath ? 0.36 : 0.10) : Color.black.opacity(0.45), radius: isPulsing ? (pulseBreath ? 14 : 6) : 12, y: 4)
        .task(id: avatarURL) {
            guard let url = avatarURL else {
                loadedImage = nil
                loadedURL = nil
                return
            }
            if let hit = AvatarImageLoader.cachedImage(for: url) {
                loadedImage = hit
                loadedURL = url
                return
            }
            let rendered = await AvatarImageLoader.load(url: url)
            guard !Task.isCancelled else { return }
            loadedImage = rendered
            loadedURL = url
        }
        .onAppear { updatePulse(isPulsing) }
        .onChange(of: isPulsing) { _, active in updatePulse(active) }
    }

    private func updatePulse(_ active: Bool) {
        if active {
            pulseBreath = false
            withAnimation(.easeInOut(duration: 0.85).repeatForever(autoreverses: true)) { pulseBreath = true }
        } else {
            withAnimation(.easeOut(duration: 0.25)) { pulseBreath = false }
        }
    }
}

private struct CameraPreviewGlassView: UIViewRepresentable {
    let session: AVCaptureSession
    func makeUIView(context: Context) -> CameraPreviewUIView {
        let view = CameraPreviewUIView()
        view.previewLayer.session = session
        view.previewLayer.videoGravity = .resizeAspectFill
        return view
    }
    func updateUIView(_ uiView: CameraPreviewUIView, context: Context) {
        if uiView.previewLayer.session !== session { uiView.previewLayer.session = session }
        uiView.previewLayer.videoGravity = .resizeAspectFill
    }
}

private final class CameraPreviewUIView: UIView {
    override class var layerClass: AnyClass { AVCaptureVideoPreviewLayer.self }
    var previewLayer: AVCaptureVideoPreviewLayer { layer as! AVCaptureVideoPreviewLayer }
    override func layoutSubviews() { super.layoutSubviews(); previewLayer.frame = bounds }
}

@MainActor
final class LiveVisionCallController: NSObject, ObservableObject, AVAudioPlayerDelegate {
    @Published var isCameraRunning = false
    @Published var isMuted = false
    @Published var isCompanionPulsing = false
    @Published var isTakingSnapshot = false
    @Published var snapshotFlash = false
    @Published var cameraPosition: AVCaptureDevice.Position = .back
    @Published var blockNotice: String?
    private(set) var isRequestingPermission = false

    nonisolated(unsafe) let captureSession = AVCaptureSession()

    private weak var activeHub: HubClient?
    private var targetAgentId: String?
    private var callActive = false
    private var hasCleanedUp = false

    private let captureQueue = DispatchQueue(label: "com.subcore.livevision.capture", qos: .userInitiated)
    private nonisolated(unsafe) let videoOutput = AVCaptureVideoDataOutput()
    private nonisolated let ciContext = CIContext(options: [.useSoftwareRenderer: false])
    private nonisolated(unsafe) var prevLumaGrid: [Float]?
    private nonisolated(unsafe) var lastFrameSentAt: TimeInterval = 0
    private nonisolated(unsafe) var frameUploadInFlight = false
    private var latestFrameJpeg: Data?
    private nonisolated(unsafe) var targetResolution: Int = 256
    private nonisolated(unsafe) var thermalFallbackEnabled: Bool = true

    private let motionManager = CMMotionManager()
    private nonisolated let imuLock = NSLock()
    private nonisolated(unsafe) var deltaRot: SIMD3<Float> = .zero
    private nonisolated(unsafe) var lastOmega: SIMD3<Float> = .zero
    private nonisolated(unsafe) var lastAccel: SIMD2<Float> = .zero
    private nonisolated(unsafe) var lastImuTimestamp: TimeInterval?

    private let audioEngine = AVAudioEngine()
    private var recognitionRequest: SFSpeechAudioBufferRecognitionRequest?
    private var recognitionTask: SFSpeechRecognitionTask?
    private var silenceTimer: Timer?
    private var liveTranscript = ""
    private let pcmLock = NSLock()
    private var pcmSamples: [Int16] = []
    private var audioPlayer: AVAudioPlayer?
    private var audioQueue: [Data] = []
    private var streamFinished = true
    private var streamTask: Task<Void, Never>?
    private var isSpeakingOrThinking = false { didSet { isCompanionPulsing = isSpeakingOrThinking } }

    func startCall(hub: HubClient, agentId: String? = nil) {
        activeHub = hub; targetAgentId = agentId; callActive = true; hasCleanedUp = false; blockNotice = nil
        cameraPosition = .back; isMuted = false
        targetResolution = hub.liveVisionResolution
        thermalFallbackEnabled = hub.liveVisionThermalFallback
        if hub.liveVisionLocalOnlyLock && !hub.isHubLocalOrTailscale {
            blockNotice = "Live Vision is locked to local Wi-Fi or Tailscale in Settings."
            return
        }
        Task {
            guard await requestCameraPermission(), callActive else {
                if callActive { blockNotice = "Enable Camera access in iOS Settings to start a live call." }
                return
            }
            startIMU()
            configureCamera(position: .back, initialSetup: true)
            startOpenMicIfAllowed()
        }
    }

    func flipCamera() {
        guard callActive else { return }
        let next: AVCaptureDevice.Position = (cameraPosition == .back) ? .front : .back
        cameraPosition = next
        configureCamera(position: next, initialSetup: false)
    }

    func toggleMute() {
        guard callActive else { return }
        isMuted.toggle()
        if isMuted { tearDownMicCapture() }
        else if !isSpeakingOrThinking { startOpenMicIfAllowed() }
    }

    /// Barge-in interrupt: cancel any in-flight reflex/cortex SSE stream, stop playback, and reopen mic.
    func interruptCompanion() {
        guard callActive, isSpeakingOrThinking else { return }
        streamTask?.cancel()
        streamTask = nil
        audioQueue.removeAll()
        streamFinished = true
        audioPlayer?.stop()
        audioPlayer = nil
        isSpeakingOrThinking = false
        if !isMuted { startOpenMicIfAllowed() }
    }

    func captureVisionSnapshot() {
        guard callActive, isCameraRunning, !isTakingSnapshot, let hub = activeHub else { return }
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        snapshotFlash = true
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(160))
            self?.snapshotFlash = false
        }
        isTakingSnapshot = true
        tearDownMicCapture()
        isSpeakingOrThinking = true
        let jpeg = latestFrameJpeg
        let aid = targetAgentId
        Task { @MainActor [weak self] in
            guard let self else { return }
            defer { self.isTakingSnapshot = false }
            if let resp = try? await hub.sendLiveVisionSnapshot(jpegData: jpeg, agentId: aid),
               self.callActive,
               let b64 = resp.audioBase64,
               let audioData = Data(base64Encoded: b64) {
                self.playCompanionAudio(audioData)
            } else {
                self.isSpeakingOrThinking = false
                if self.callActive && !self.isMuted { self.startOpenMicIfAllowed() }
            }
        }
    }

    func endCall(hub: HubClient? = nil) {
        guard !hasCleanedUp else { return }
        hasCleanedUp = true; callActive = false; isSpeakingOrThinking = false; latestFrameJpeg = nil
        tearDownMicCapture()
        streamTask?.cancel(); streamTask = nil
        audioQueue.removeAll(); streamFinished = true
        audioPlayer?.stop(); audioPlayer = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        motionManager.stopDeviceMotionUpdates()

        captureQueue.async { [weak self] in
            guard let self else { return }
            self.videoOutput.setSampleBufferDelegate(nil, queue: nil)
            if self.captureSession.isRunning { self.captureSession.stopRunning() }
            self.prevLumaGrid = nil; self.frameUploadInFlight = false
            Task { @MainActor [weak self] in self?.isCameraRunning = false }
        }
        if let targetHub = hub ?? activeHub {
            let aid = targetAgentId
            Task { await targetHub.clearLiveVisionBuffer(agentId: aid) }
        }
    }

    private func requestCameraPermission() async -> Bool {
        switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .authorized: return true
        case .notDetermined:
            isRequestingPermission = true
            defer { isRequestingPermission = false }
            return await withCheckedContinuation { cont in AVCaptureDevice.requestAccess(for: .video) { cont.resume(returning: $0) } }
        default: return false
        }
    }

    private func configureCamera(position: AVCaptureDevice.Position, initialSetup: Bool) {
        captureQueue.async { [weak self] in
            guard let self else { return }
            self.captureSession.beginConfiguration()
            if initialSetup {
                // Keep video-only camera capture from hijacking AVAudioSession routing/volume.
                self.captureSession.usesApplicationAudioSession = false
                self.captureSession.automaticallyConfiguresApplicationAudioSession = false
                self.captureSession.sessionPreset = .vga640x480
            }
            for input in self.captureSession.inputs { self.captureSession.removeInput(input) }

            guard let device = AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: position),
                  let input = try? AVCaptureDeviceInput(device: device),
                  self.captureSession.canAddInput(input) else {
                self.captureSession.commitConfiguration()
                if initialSetup { Task { @MainActor [weak self] in self?.blockNotice = "Camera unavailable on this device." } }
                return
            }
            self.captureSession.addInput(input)
            if initialSetup {
                for output in self.captureSession.outputs { self.captureSession.removeOutput(output) }
                self.videoOutput.videoSettings = [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA]
                self.videoOutput.alwaysDiscardsLateVideoFrames = true
                self.videoOutput.setSampleBufferDelegate(self, queue: self.captureQueue)
                if self.captureSession.canAddOutput(self.videoOutput) { self.captureSession.addOutput(self.videoOutput) }
            }
            if let conn = self.videoOutput.connection(with: .video) {
                if conn.isVideoRotationAngleSupported(90) { conn.videoRotationAngle = 90 }
                conn.isVideoMirrored = (position == .front)
            }
            self.captureSession.commitConfiguration()
            self.prevLumaGrid = nil
            if initialSetup {
                self.captureSession.startRunning()
                Task { @MainActor [weak self] in
                    guard let self, self.callActive else { return }
                    self.isCameraRunning = true
                }
            }
        }
    }

    private func startIMU() {
        guard motionManager.isDeviceMotionAvailable else { return }
        imuLock.lock(); deltaRot = .zero; lastOmega = .zero; lastAccel = .zero; lastImuTimestamp = nil; imuLock.unlock()
        motionManager.deviceMotionUpdateInterval = 1.0 / 60.0
        let queue = OperationQueue(); queue.name = "com.subcore.livevision.imu"; queue.maxConcurrentOperationCount = 1
        motionManager.startDeviceMotionUpdates(to: queue) { [weak self] motion, _ in
            guard let self, let motion else { return }
            let rate = motion.rotationRate, accel = motion.userAcceleration
            self.imuLock.lock()
            let dt = self.lastImuTimestamp.map { Float(max(0.0, min(0.2, motion.timestamp - $0))) } ?? (1.0 / 60.0)
            self.lastImuTimestamp = motion.timestamp
            let omega = SIMD3<Float>(Float(rate.x), Float(rate.y), Float(rate.z))
            self.deltaRot += omega * dt; self.lastOmega = omega; self.lastAccel = SIMD2<Float>(Float(accel.x), Float(accel.y))
            self.imuLock.unlock()
        }
    }

    private nonisolated func consumeImuSnapshot() -> (headerData: Data, angularSpeed: Float) {
        imuLock.lock(); let (dR, w, a) = (deltaRot, lastOmega, lastAccel); deltaRot = .zero; imuLock.unlock()
        var data = Data(capacity: 32)
        for value in [dR.x, dR.y, dR.z, w.x, w.y, w.z, a.x, a.y] {
            var bits = value.bitPattern.littleEndian
            withUnsafeBytes(of: &bits) { data.append(contentsOf: $0) }
        }
        return (data, sqrt(w.x * w.x + w.y * w.y + w.z * w.z))
    }

    private func startOpenMicIfAllowed() {
        guard callActive, !isMuted, !isSpeakingOrThinking else { return }
        Task {
            isRequestingPermission = true
            let speechAuth = await withCheckedContinuation { cont in SFSpeechRecognizer.requestAuthorization { cont.resume(returning: $0) } }
            guard speechAuth == .authorized, callActive, !isMuted, !isSpeakingOrThinking else { isRequestingPermission = false; return }
            let micAllowed = await AVAudioApplication.requestRecordPermission()
            isRequestingPermission = false
            guard micAllowed, callActive, !isMuted, !isSpeakingOrThinking else { return }
            beginMicCapture()
        }
    }

    private func tearDownMicCapture() {
        silenceTimer?.invalidate(); silenceTimer = nil
        if audioEngine.isRunning { audioEngine.stop() }
        audioEngine.inputNode.removeTap(onBus: 0)
        audioEngine.reset()
        recognitionRequest?.endAudio(); recognitionTask?.cancel()
        recognitionRequest = nil; recognitionTask = nil
    }

    private func configureAudioSessionForListening() throws {
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(
            .playAndRecord,
            mode: .default,
            options: [.defaultToSpeaker, .allowBluetoothHFP, .allowBluetoothA2DP]
        )
        try session.setActive(true)
        if session.currentRoute.outputs.contains(where: { $0.portType == .builtInReceiver }) {
            try? session.overrideOutputAudioPort(.speaker)
        }
    }

    private func configureAudioSessionForPlayback() throws {
        let session = AVAudioSession.sharedInstance()
        if session.category != .playback || session.mode != .default {
            try session.setCategory(.playback, mode: .default, options: [])
        }
        try session.setActive(true)
    }

    private func beginMicCapture() {
        guard callActive, !isMuted, !isSpeakingOrThinking else { return }
        tearDownMicCapture()
        do {
            try configureAudioSessionForListening()

            pcmLock.lock(); pcmSamples.removeAll(keepingCapacity: true); pcmLock.unlock()
            liveTranscript = ""
            let req = SFSpeechAudioBufferRecognitionRequest(); req.shouldReportPartialResults = true
            recognitionRequest = req

            let inputNode = audioEngine.inputNode
            let hwFormat = inputNode.outputFormat(forBus: 0)
            guard hwFormat.sampleRate > 0, hwFormat.channelCount > 0 else { return }
            let strideRatio = max(8000.0, hwFormat.sampleRate) / 16000.0
            inputNode.removeTap(onBus: 0)
            inputNode.installTap(onBus: 0, bufferSize: 2048, format: hwFormat) { [weak self] buffer, _ in
                req.append(buffer)
                guard let self, let channel = buffer.floatChannelData?[0] else { return }
                let frames = Int(buffer.frameLength); var downsampled: [Int16] = []; var pos = 0.0
                while Int(pos) < frames { downsampled.append(Int16(max(-1.0, min(1.0, Double(channel[Int(pos)]))) * 32767.0)); pos += strideRatio }
                self.pcmLock.lock()
                if self.pcmSamples.count < 16000 * 12 { self.pcmSamples.append(contentsOf: downsampled) }
                self.pcmLock.unlock()
            }
            audioEngine.prepare(); try audioEngine.start()

            if let recognizer = SFSpeechRecognizer(locale: Locale(identifier: "en-US")) {
                recognitionTask = recognizer.recognitionTask(with: req) { [weak self] result, err in
                    guard let self else { return }
                    Task { @MainActor [weak self] in
                        guard let self, self.callActive, !self.isMuted, !self.isSpeakingOrThinking else { return }
                        if let result {
                            let tx = result.bestTranscription.formattedString
                            if !tx.isEmpty { self.liveTranscript = tx; self.armEndOfSpeechTimer() }
                            if result.isFinal, !tx.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { self.sendSpokenTurn() }
                        } else if err != nil, self.liveTranscript.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                            try? await Task.sleep(nanoseconds: 320_000_000)
                            if self.callActive && !self.isMuted && !self.isSpeakingOrThinking { self.beginMicCapture() }
                        }
                    }
                }
            }
        } catch {}
    }

    private func armEndOfSpeechTimer() {
        silenceTimer?.invalidate()
        silenceTimer = Timer.scheduledTimer(withTimeInterval: 1.25, repeats: false) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, self.callActive, !self.isMuted, !self.isSpeakingOrThinking else { return }
                if !self.liveTranscript.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { self.sendSpokenTurn() }
            }
        }
    }

    private func sendSpokenTurn() {
        guard let hub = activeHub else { return }
        tearDownMicCapture()
        let tx = liveTranscript.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !tx.isEmpty else { startOpenMicIfAllowed(); return }

        pcmLock.lock(); let samples = pcmSamples; pcmSamples.removeAll(); pcmLock.unlock()
        let pcmB64: String? = samples.count >= 4000 ? samples.withUnsafeBufferPointer { Data(buffer: $0).base64EncodedString() } : nil

        isSpeakingOrThinking = true
        try? configureAudioSessionForPlayback()
        audioQueue.removeAll()
        streamFinished = false
        streamTask?.cancel()
        streamTask = Task { [weak self] in
            guard let self else { return }
            defer {
                if !Task.isCancelled {
                    self.streamFinished = true
                    if self.audioPlayer?.isPlaying != true && self.audioQueue.isEmpty {
                        self.isSpeakingOrThinking = false
                        if self.callActive && !self.isMuted { self.startOpenMicIfAllowed() }
                    }
                }
            }
            try? await hub.streamVoiceTurn(
                transcript: tx,
                pcm16Base64: pcmB64,
                voice: hub.voice(for: self.targetAgentId),
                includeLiveFrame: true,
                agentId: self.targetAgentId
            ) { [weak self] chunkData in
                guard let self, self.callActive, !Task.isCancelled else { return }
                self.enqueueCompanionAudio(chunkData)
            }
        }
    }

    private func enqueueCompanionAudio(_ audioData: Data) {
        guard callActive else { return }
        audioQueue.append(audioData)
        if audioPlayer?.isPlaying != true {
            playNextQueuedAudio()
        }
    }

    private func playNextQueuedAudio() {
        guard callActive else { audioQueue.removeAll(); return }
        guard !audioQueue.isEmpty else {
            if streamFinished {
                isSpeakingOrThinking = false
                if !isMuted { startOpenMicIfAllowed() }
            }
            return
        }
        let next = audioQueue.removeFirst()
        playCompanionAudio(next)
    }

    private func playCompanionAudio(_ audioData: Data) {
        guard callActive else { return }
        tearDownMicCapture()
        do {
            try configureAudioSessionForPlayback()
            let player = try AVAudioPlayer(data: audioData)
            player.volume = 1.0
            player.delegate = self
            player.prepareToPlay()
            audioPlayer = player
            isSpeakingOrThinking = true
            player.play()
        } catch {
            playNextQueuedAudio()
        }
    }

    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        Task { @MainActor [weak self] in
            guard let self else { return }
            self.audioPlayer = nil
            guard self.callActive else { return }
            if !self.audioQueue.isEmpty {
                self.playNextQueuedAudio()
                return
            }
            guard self.streamFinished else { return }
            self.isSpeakingOrThinking = false
            guard !self.isMuted else { return }
            try? await Task.sleep(nanoseconds: 220_000_000)
            if self.callActive && !self.isMuted && !self.isSpeakingOrThinking { self.startOpenMicIfAllowed() }
        }
    }

    private nonisolated func computeLumaGrid8x8(from pixelBuffer: CVPixelBuffer) -> [Float] {
        CVPixelBufferLockBaseAddress(pixelBuffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(pixelBuffer, .readOnly) }
        guard let base = CVPixelBufferGetBaseAddress(pixelBuffer) else { return Array(repeating: 0, count: 64) }
        let width = CVPixelBufferGetWidth(pixelBuffer), height = CVPixelBufferGetHeight(pixelBuffer), bpr = CVPixelBufferGetBytesPerRow(pixelBuffer)
        let ptr = base.assumingMemoryBound(to: UInt8.self)
        var grid = [Float](repeating: 0, count: 64)
        let cellW = max(1, width / 8), cellH = max(1, height / 8), stepX = max(1, cellW / 4), stepY = max(1, cellH / 4)
        for gy in 0..<8 {
            let yStart = gy * cellH, yEnd = min(height, yStart + cellH)
            for gx in 0..<8 {
                let xStart = gx * cellW, xEnd = min(width, xStart + cellW)
                var sum: Float = 0; var count = 0; var y = yStart
                while y < yEnd {
                    let row = y * bpr; var x = xStart
                    while x < xEnd {
                        let px = row + x * 4
                        sum += (0.299 * Float(ptr[px + 2]) + 0.587 * Float(ptr[px + 1]) + 0.114 * Float(ptr[px])) / 255.0
                        count += 1; x += stepX
                    }
                    y += stepY
                }
                grid[gy * 8 + gx] = count > 0 ? sum / Float(count) : 0
            }
        }
        return grid
    }

    private nonisolated func encodeCenterSquareJPEG(from pixelBuffer: CVPixelBuffer, dimension: Int) -> Data? {
        let ciImage = CIImage(cvPixelBuffer: pixelBuffer), extent = ciImage.extent, side = min(extent.width, extent.height)
        guard side > 0 else { return nil }
        let crop = CGRect(x: extent.midX - side * 0.5, y: extent.midY - side * 0.5, width: side, height: side)
        let scaled = ciImage.cropped(to: crop)
            .transformed(by: CGAffineTransform(translationX: -crop.origin.x, y: -crop.origin.y))
            .transformed(by: CGAffineTransform(scaleX: CGFloat(dimension) / side, y: CGFloat(dimension) / side))
        guard let cgImg = ciContext.createCGImage(scaled, from: CGRect(x: 0, y: 0, width: dimension, height: dimension)) else { return nil }
        return UIImage(cgImage: cgImg).jpegData(compressionQuality: 0.75)
    }
}

extension LiveVisionCallController: AVCaptureVideoDataOutputSampleBufferDelegate {
    nonisolated func captureOutput(_ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
        guard !frameUploadInFlight, let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
        let now = CACurrentMediaTime()
        let (thermalMode, thermalMinInterval): (String, TimeInterval)
        if thermalFallbackEnabled {
            switch ProcessInfo.processInfo.thermalState {
            case .critical: return
            case .serious: (thermalMode, thermalMinInterval) = ("2hz", 0.50)
            default: (thermalMode, thermalMinInterval) = ("8hz", 0.125)
            }
        } else { (thermalMode, thermalMinInterval) = ("8hz", 0.125) }

        let grid = computeLumaGrid8x8(from: pixelBuffer)
        var blockMaxL1: Float = 0
        if let prev = prevLumaGrid, prev.count == grid.count {
            for i in 0..<grid.count { blockMaxL1 = max(blockMaxL1, abs(grid[i] - prev[i])) }
        }
        prevLumaGrid = grid

        let (imuHeaderData, angularSpeed) = consumeImuSnapshot()
        let panning = angularSpeed >= 0.45
        let desiredInterval = (panning || blockMaxL1 <= 0.06) ? max(thermalMinInterval, 0.50) : thermalMinInterval
        guard (now - lastFrameSentAt) >= desiredInterval,
              let jpegData = encodeCenterSquareJPEG(from: pixelBuffer, dimension: targetResolution) else { return }

        lastFrameSentAt = now; frameUploadInFlight = true
        Task { @MainActor [weak self] in
            guard let self else { return }
            self.latestFrameJpeg = jpegData
            defer { self.captureQueue.async { [weak self] in self?.frameUploadInFlight = false } }
            guard self.callActive, let hub = self.activeHub else { return }
            if let response = try? await hub.sendLiveVisionFrame(
                jpegData: jpegData, imuHeaderData: imuHeaderData, lumaGrid: grid,
                tier1Score: blockMaxL1, panning: panning, thermalMode: thermalMode,
                agentId: self.targetAgentId
            ), self.callActive, response.triggered, !self.isSpeakingOrThinking,
               let b64 = response.audioBase64, let audioData = Data(base64Encoded: b64) {
                self.playCompanionAudio(audioData)
            }
        }
    }
}
