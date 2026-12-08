import Foundation
import FoundationModels

@Generable
struct ExtractedBelief: Codable {
    @Guide(description: "Must be one of: thought_patterns, training_recovery, home_and_evening")
    var topic_slug: String

    @Guide(description: "One concise, factual sentence capturing a durable preference, pattern, goal, or temporary physical constraint from the user's words")
    var text: String

    @Guide(description: "Days until expiry for temporary constraints like muscle soreness (e.g. 7), or 0 if durable/permanent")
    var ttl_days: Int
}

@Generable
struct ExtractedBeliefsResponse: Codable {
    @Guide(description: "Up to 4 genuinely useful beliefs extracted from the user messages; empty if only small talk")
    var beliefs: [ExtractedBelief]
}

@main
struct AppleFMHelper {
    static func main() async {
        let args = CommandLine.arguments
        if args.contains("--check") {
            switch SystemLanguageModel.default.availability {
            case .available:
                print("available")
                exit(0)
            case .unavailable(let reason):
                fputs("unavailable: \(reason)\n", stderr)
                exit(2)
            }
        }

        var mode = "text"
        if let idx = args.firstIndex(of: "--mode"), idx + 1 < args.count {
            mode = args[idx + 1]
        }

        var systemInstructions = "You are a concise, helpful local assistant."
        if let idx = args.firstIndex(of: "--instructions"), idx + 1 < args.count {
            systemInstructions = args[idx + 1]
        }

        let stdinData = FileHandle.standardInput.readDataToEndOfFile()
        guard let prompt = String(data: stdinData, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines),
              !prompt.isEmpty
        else {
            fputs("Empty prompt on stdin\n", stderr)
            exit(1)
        }

        guard case .available = SystemLanguageModel.default.availability else {
            fputs("Apple on-device FoundationModel is not available on this device\n", stderr)
            exit(2)
        }

        do {
            let session = LanguageModelSession(instructions: systemInstructions)
            if mode == "extract-beliefs" {
                let response = try await session.respond(to: prompt, generating: ExtractedBeliefsResponse.self)
                let data = try JSONEncoder().encode(response.content)
                if let json = String(data: data, encoding: .utf8) {
                    print(json)
                }
            } else {
                let response = try await session.respond(to: prompt)
                print(response.content.trimmingCharacters(in: .whitespacesAndNewlines))
            }
        } catch {
            fputs("FoundationModels error: \(error)\n", stderr)
            exit(1)
        }
    }
}
