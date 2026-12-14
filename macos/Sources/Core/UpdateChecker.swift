import Foundation

enum UpdateChecker {
    static let repoURL = URL(string: "https://github.com/Ritolino/Peralink")!
    static let releasesURL = URL(string: "https://github.com/Ritolino/Peralink/releases/latest")!
    private static let apiURL = URL(string: "https://api.github.com/repos/Ritolino/Peralink/releases/latest")!

    /// Checks GitHub Releases API once on explicit user action.
    /// Never called automatically.
    static func checkLatestRelease(currentVersion: String) async -> UpdateCheckState {
        var req = URLRequest(url: apiURL, timeoutInterval: 10)
        req.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        req.setValue("Peralink-Updater/1.0", forHTTPHeaderField: "User-Agent")

        do {
            let (data, response) = try await URLSession.shared.data(for: req)
            guard let http = response as? HTTPURLResponse else {
                return .message("Invalid GitHub response.")
            }
            if http.statusCode == 404 {
                return .message("No releases published on GitHub yet (current: v\(currentVersion)).")
            }
            guard http.statusCode == 200 else {
                return .message("GitHub returned status \(http.statusCode).")
            }
            guard let json = try JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let tag = json["tag_name"] as? String
            else {
                return .message("No releases published on GitHub yet (current: v\(currentVersion)).")
            }
            let clean = tag.trimmingCharacters(in: .whitespacesAndNewlines)
                .trimmingCharacters(in: CharacterSet(charactersIn: "v"))
            if isNewer(remote: clean, local: currentVersion) {
                return .available(version: tag, url: releasesURL.absoluteString)
            } else {
                return .upToDate("v\(currentVersion)")
            }
        } catch {
            return .message("Unable to reach GitHub. Check your internet connection.")
        }
    }

    private static func isNewer(remote: String, local: String) -> Bool {
        let parse: (String) -> (Int, Int, Int) = { s in
            let parts = s.split(separator: ".").map { Int($0) ?? 0 }
            let a = parts.count > 0 ? parts[0] : 0
            let b = parts.count > 1 ? parts[1] : 0
            let c = parts.count > 2 ? parts[2] : 0
            return (a, b, c)
        }
        let r = parse(remote)
        let l = parse(local)
        return (r.0, r.1, r.2) > (l.0, l.1, l.2)
    }
}
