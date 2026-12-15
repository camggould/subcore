#import <AVFoundation/AVFoundation.h>
#import <Foundation/Foundation.h>
#import <Speech/Speech.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

typedef void (*subcore_stt_callback_t)(
    uint64_t session_id, int32_t event_kind,
    const char *text, const char *code, const char *message, void *user_data);

enum { STT_LISTENING = 0, STT_PARTIAL = 1, STT_FINAL = 2, STT_STOPPED = 3, STT_ERROR = 4 };

static dispatch_queue_t gQueue = nil;
static uint64_t gSessionId = 0;
static BOOL gStopping = NO, gEmittedText = NO;
static AVAudioEngine *gEngine = nil;
static SFSpeechRecognizer *gRecognizer = nil;
static SFSpeechAudioBufferRecognitionRequest *gRequest = nil;
static SFSpeechRecognitionTask *gTask = nil;
static id gAudioObserver = nil;
static subcore_stt_callback_t gCb = NULL;
static void *gUserData = NULL;

static dispatch_queue_t stt_queue(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{ gQueue = dispatch_queue_create("com.subcore.stt.serial", DISPATCH_QUEUE_SERIAL); });
    return gQueue;
}

static const char *mic_status_str(AVAuthorizationStatus s) {
    switch (s) {
        case AVAuthorizationStatusAuthorized: return "authorized";
        case AVAuthorizationStatusNotDetermined: return "not_determined";
        case AVAuthorizationStatusDenied: return "denied";
        case AVAuthorizationStatusRestricted: return "restricted";
    }
    return "unknown";
}

static const char *speech_status_str(SFSpeechRecognizerAuthorizationStatus s) {
    switch (s) {
        case SFSpeechRecognizerAuthorizationStatusAuthorized: return "authorized";
        case SFSpeechRecognizerAuthorizationStatusNotDetermined: return "not_determined";
        case SFSpeechRecognizerAuthorizationStatusDenied: return "denied";
        case SFSpeechRecognizerAuthorizationStatusRestricted: return "restricted";
    }
    return "unknown";
}

static SFSpeechRecognizer *resolve_recognizer(const char *locale_utf8, NSString **outId) {
    if (locale_utf8 && locale_utf8[0] != '\0') {
        NSString *raw = [NSString stringWithUTF8String:locale_utf8];
        if (raw.length > 0) {
            NSLocale *req = [NSLocale localeWithLocaleIdentifier:raw];
            SFSpeechRecognizer *rec = [[SFSpeechRecognizer alloc] initWithLocale:req];
            if (rec) { if (outId) *outId = rec.locale.localeIdentifier ?: req.localeIdentifier; return rec; }
        }
    }
    NSLocale *cur = [NSLocale currentLocale];
    SFSpeechRecognizer *curRec = [[SFSpeechRecognizer alloc] initWithLocale:cur];
    if (curRec) { if (outId) *outId = curRec.locale.localeIdentifier ?: cur.localeIdentifier; return curRec; }
    SFSpeechRecognizer *fb = [[SFSpeechRecognizer alloc] initWithLocale:[NSLocale localeWithLocaleIdentifier:@"en-US"]];
    if (outId) *outId = fb.locale.localeIdentifier ?: @"en-US";
    return fb;
}

static void emit_locked(uint64_t sid, int32_t kind, NSString *text, NSString *code, NSString *msg) {
    if (!gCb) return;
    gCb(sid, kind, text ? text.UTF8String : NULL, code ? code.UTF8String : NULL, msg ? msg.UTF8String : NULL, gUserData);
}

static void teardown_audio_locked(void) {
    if (gAudioObserver) { [[NSNotificationCenter defaultCenter] removeObserver:gAudioObserver]; gAudioObserver = nil; }
    if (gEngine) {
        @try { [gEngine.inputNode removeTapOnBus:0]; } @catch (__unused NSException *e) {}
        @try { if (gEngine.isRunning) [gEngine stop]; [gEngine reset]; } @catch (__unused NSException *e) {}
        gEngine = nil;
    }
    if (gRequest) { @try { [gRequest endAudio]; } @catch (__unused NSException *e) {} gRequest = nil; }
}

static void teardown_all_locked(BOOL cancelTask) {
    teardown_audio_locked();
    if (gTask) {
        @try { if (cancelTask) [gTask cancel]; else [gTask finish]; } @catch (__unused NSException *e) {}
        gTask = nil;
    }
    gRecognizer = nil; gStopping = NO; gEmittedText = NO;
}

static void fail_locked(uint64_t sid, NSString *code, NSString *msg) {
    if (gSessionId != sid) return;
    gSessionId = 0;
    teardown_all_locked(YES);
    emit_locked(sid, STT_ERROR, nil, code, msg);
}

static void stop_locked(uint64_t sid) {
    if (gSessionId != sid) return;
    gSessionId = 0;
    teardown_all_locked(YES);
    emit_locked(sid, STT_STOPPED, nil, nil, nil);
}

static void begin_recognition_locked(uint64_t sid, NSString *localeStr) {
    if (gSessionId != sid) return;
    NSString *resolved = @"en-US";
    SFSpeechRecognizer *rec = resolve_recognizer(localeStr ? localeStr.UTF8String : NULL, &resolved);
    if (!rec) { fail_locked(sid, @"locale_unsupported", @"Speech recognition is unavailable for this locale."); return; }
    if (!rec.supportsOnDeviceRecognition) {
        fail_locked(sid, @"on_device_unavailable", @"On-device speech model unavailable. Enable Dictation in System Settings > Keyboard.");
        return;
    }
    if (!rec.isAvailable) { fail_locked(sid, @"recognizer_unavailable", @"On-device speech recognizer is temporarily unavailable."); return; }

    SFSpeechAudioBufferRecognitionRequest *req = [[SFSpeechAudioBufferRecognitionRequest alloc] init];
    req.shouldReportPartialResults = YES;
    req.requiresOnDeviceRecognition = YES;
    req.taskHint = SFSpeechRecognitionTaskHintDictation;
    if (@available(macOS 13.0, *)) { req.addsPunctuation = YES; }

    AVAudioEngine *engine = [[AVAudioEngine alloc] init];
    AVAudioInputNode *input = engine.inputNode;
    AVAudioFormat *fmt = nil;
    @try { fmt = [input outputFormatForBus:0]; } @catch (NSException *ex) {
        fail_locked(sid, @"no_input_device", ex.reason ?: @"No microphone input device is available.");
        return;
    }
    if (!fmt || fmt.channelCount == 0 || fmt.sampleRate <= 0.0) {
        fail_locked(sid, @"no_input_device", @"No active microphone input device detected.");
        return;
    }

    @try {
        [input removeTapOnBus:0];
        [input installTapOnBus:0 bufferSize:1024 format:fmt block:^(AVAudioPCMBuffer *buf, __unused AVAudioTime *when) {
            [req appendAudioPCMBuffer:buf];
        }];
        [engine prepare];
        NSError *err = nil;
        if (![engine startAndReturnError:&err]) {
            [input removeTapOnBus:0];
            fail_locked(sid, @"audio_start_failed", err.localizedDescription ?: @"Could not start microphone capture.");
            return;
        }
    } @catch (NSException *ex) {
        @try { [input removeTapOnBus:0]; [engine stop]; } @catch (__unused NSException *inner) {}
        fail_locked(sid, @"audio_start_failed", ex.reason ?: @"Could not start microphone capture.");
        return;
    }

    gRecognizer = rec; gRequest = req; gEngine = engine; gStopping = NO; gEmittedText = NO;
    gAudioObserver = [[NSNotificationCenter defaultCenter]
        addObserverForName:AVAudioEngineConfigurationChangeNotification object:engine queue:nil
                usingBlock:^(__unused NSNotification *note) {
        dispatch_async(stt_queue(), ^{
            if (gSessionId == sid && !gStopping) fail_locked(sid, @"audio_interrupted", @"Audio input changed — dictation stopped.");
        });
    }];

    gTask = [rec recognitionTaskWithRequest:req resultHandler:^(SFSpeechRecognitionResult * _Nullable res, NSError * _Nullable err) {
        dispatch_async(stt_queue(), ^{
            if (gSessionId != sid) return;
            if (res) {
                NSString *tx = res.bestTranscription.formattedString ?: @"";
                if (tx.length > 0) {
                    gEmittedText = YES;
                    emit_locked(sid, res.isFinal ? STT_FINAL : STT_PARTIAL, tx, nil, nil);
                }
                if (res.isFinal) { stop_locked(sid); return; }
            }
            if (err) {
                if (gStopping || err.code == 216 || err.code == 203 || (err.code == 1110 && gEmittedText)) {
                    stop_locked(sid); return;
                }
                if (err.code == 1110) { fail_locked(sid, @"no_speech", @"No speech detected."); return; }
                NSString *desc = err.localizedDescription ?: @"Speech recognition failed.";
                NSString *low = desc.lowercaseString;
                if ([low containsString:@"on-device"] || [low containsString:@"asset"] || [low containsString:@"model"]) {
                    fail_locked(sid, @"on_device_unavailable", @"On-device speech model unavailable. Enable Dictation in System Settings > Keyboard.");
                } else {
                    fail_locked(sid, @"recognition_error", desc);
                }
            }
        });
    }];
    emit_locked(sid, STT_LISTENING, resolved, nil, nil);
}

static void check_speech_auth_locked(uint64_t sid, NSString *localeStr) {
    if (gSessionId != sid) return;
    SFSpeechRecognizerAuthorizationStatus st = [SFSpeechRecognizer authorizationStatus];
    if (st == SFSpeechRecognizerAuthorizationStatusAuthorized) { begin_recognition_locked(sid, localeStr); return; }
    if (st == SFSpeechRecognizerAuthorizationStatusDenied || st == SFSpeechRecognizerAuthorizationStatusRestricted) {
        fail_locked(sid, @"speech_denied", @"Speech Recognition denied. Enable it in System Settings > Privacy & Security > Speech Recognition.");
        return;
    }
    [SFSpeechRecognizer requestAuthorization:^(SFSpeechRecognizerAuthorizationStatus next) {
        dispatch_async(stt_queue(), ^{
            if (gSessionId != sid) return;
            if (next == SFSpeechRecognizerAuthorizationStatusAuthorized) begin_recognition_locked(sid, localeStr);
            else fail_locked(sid, @"speech_denied", @"Speech Recognition denied. Enable it in System Settings > Privacy & Security > Speech Recognition.");
        });
    }];
}

int32_t subcore_stt_probe(const char *locale_utf8, char *out_json, size_t out_cap) {
    @autoreleasepool {
        if (!out_json || out_cap == 0) return -1;
        NSString *resolved = @"en-US";
        SFSpeechRecognizer *rec = resolve_recognizer(locale_utf8, &resolved);
        BOOL onDev = rec != nil && rec.supportsOnDeviceRecognition;
        BOOL avail = rec != nil && rec.isAvailable;
        const char *mic = mic_status_str([AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio]);
        const char *sp = speech_status_str([SFSpeechRecognizer authorizationStatus]);
        NSString *reason = nil;
        if (!strcmp(mic, "denied") || !strcmp(mic, "restricted")) reason = @"Microphone permission denied in macOS Privacy & Security.";
        else if (!strcmp(sp, "denied") || !strcmp(sp, "restricted")) reason = @"Speech Recognition permission denied in macOS Privacy & Security.";
        else if (!rec) reason = @"Speech recognition is unavailable for this locale.";
        else if (!onDev) reason = @"On-device speech model unavailable. Enable Dictation in System Settings > Keyboard.";
        else if (!avail) reason = @"On-device speech recognizer is temporarily unavailable.";

        NSMutableDictionary *d = [@{
            @"supported": @YES, @"on_device_available": @((BOOL)(onDev && avail)),
            @"locale": resolved ?: @"en-US",
            @"mic_permission": [NSString stringWithUTF8String:mic],
            @"speech_permission": [NSString stringWithUTF8String:sp],
        } mutableCopy];
        if (reason) d[@"reason"] = reason;
        NSData *data = [NSJSONSerialization dataWithJSONObject:d options:0 error:nil];
        if (!data) return -2;
        if (data.length + 1 > out_cap) return -3;
        memcpy(out_json, data.bytes, data.length);
        out_json[data.length] = '\0';
        return (int32_t)data.length;
    }
}

void subcore_stt_start(uint64_t sid, const char *locale_utf8, subcore_stt_callback_t cb, void *user_data) {
    NSString *loc = (locale_utf8 && locale_utf8[0]) ? [NSString stringWithUTF8String:locale_utf8] : nil;
    dispatch_async(stt_queue(), ^{
        @autoreleasepool {
            if (gSessionId != 0) {
                uint64_t prev = gSessionId;
                gSessionId = 0; teardown_all_locked(YES); emit_locked(prev, STT_STOPPED, nil, nil, nil);
            }
            gCb = cb; gUserData = user_data; gSessionId = sid; gStopping = NO; gEmittedText = NO;
            AVAuthorizationStatus mic = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
            if (mic == AVAuthorizationStatusAuthorized) { check_speech_auth_locked(sid, loc); return; }
            if (mic == AVAuthorizationStatusDenied || mic == AVAuthorizationStatusRestricted) {
                fail_locked(sid, @"microphone_denied", @"Microphone permission denied. Enable it in System Settings > Privacy & Security > Microphone.");
                return;
            }
            [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio completionHandler:^(BOOL granted) {
                dispatch_async(stt_queue(), ^{
                    if (gSessionId != sid) return;
                    if (granted) check_speech_auth_locked(sid, loc);
                    else fail_locked(sid, @"microphone_denied", @"Microphone permission denied. Enable it in System Settings > Privacy & Security > Microphone.");
                });
            }];
        }
    });
}

void subcore_stt_stop(uint64_t sid, bool immediate) {
    dispatch_async(stt_queue(), ^{
        @autoreleasepool {
            if (gSessionId == 0 || (sid != 0 && gSessionId != sid)) return;
            uint64_t target = gSessionId;
            if (immediate || !gTask) { stop_locked(target); return; }
            gStopping = YES;
            teardown_audio_locked();
            @try { [gTask finish]; } @catch (__unused NSException *ex) { stop_locked(target); return; }
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(350 * NSEC_PER_MSEC)), stt_queue(), ^{
                if (gSessionId == target) stop_locked(target);
            });
        }
    });
}
