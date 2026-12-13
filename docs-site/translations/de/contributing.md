# Zu SuproWire beitragen

Dieses Repository enthält den Client, die Plugins, das Protokoll, die Server
für den Eigenbetrieb, die Website und die Dokumentation. SuproWire Cloud
entwickeln und betreiben wir separat. Builds und Tests im öffentlichen
Repository müssen ohne Zugriff auf private Repositorys funktionieren.

Bevor das Cloud-Team die festgelegte Version des öffentlichen Kerns ändert,
führt es die Integrationstests im privaten Repository mit dem neuen Commit aus.

Beginne mit einer frischen Arbeitskopie des Repositorys. Du brauchst Rust ab
Version 1.95, Cargo, rustfmt, Clippy und eine C-Toolchain. Wenn du Abhängigkeiten
änderst, nimm auch `Cargo.lock` in den Commit auf. Führe vor einem Pull Request
die Prüfungen im Abschnitt zur Entwicklung in der [Projektübersicht](./overview.md)
aus. Dokumentiere Änderungen am Protokoll und füge bei Verhaltensänderungen
einen Regressionstest hinzu. Lege bei Datenbankänderungen eine Migration bei
und teste sowohl Neuinstallationen als auch Upgrades.

Nutze fiktive Testkonten, lokale Server und temporäre Verzeichnisse. Nimm
keine Profile, Einladungen, Datenbanksnapshots, privaten Hostnamen,
Chatprotokolle oder Bilder aus echten Unterhaltungen in Commits auf.
Tests sollen ohne gehostete Dienste und persönliche Zugangsdaten laufen.

Beschreibe, was sich für die Nutzer ändert und welche Prüfungen du
durchgeführt hast. Melde sensible Probleme über das
[Verfahren für Sicherheitsmeldungen](./security.md).

## Eine Version veröffentlichen

Aktualisiere beide Cargo-Pakete und ihre `Cargo.lock`-Dateien, beide
Plugin-Manifeste, die Ersatzversion in `web/index.html`, die Einladungsseite,
das Installationsprogramm und die Anleitungen. Aktualisiere nach Änderungen
an `scripts/pair.sh` die zugehörige SHA-256-Prüfsumme in `docs/invitations.md`
und `docs/upgrade.md`. Lege die Versionshinweise in
`.github/release-notes/vX.Y.Z.md` ab.

Führe zusätzlich zu den Rust-Tests die [lokalen Prüfungen für Cloudflare Workers](./cloudflare.md)
und `node --test tests/claude_desktop.mjs` aus. Prüfe mit
`claude plugin validate integrations/claude/suprowire` die Einschränkungen
der Host-API, die die Node-Testumgebung nicht durchsetzen kann. Die CI
verwendet eine festgelegte Version von Claude Code und überprüft deren Archiv,
bevor sie denselben Befehl ausführt.

Sobald der Commit auf `main` liegt, pushe das passende Tag `vX.Y.Z` oder
starte auf `main` unter **Actions → Release → Run workflow** den Workflow
mit diesem Tag. Beim manuellen Start wird das Tag am getesteten Commit
angelegt. Beide Wege führen die CI aus und prüfen Client und Server für jede
Zielplattform. Sie veröffentlichen die Archive, die SHA-256-Prüfsummen und
deren Ed25519-Signatur und legen in GHCR ein privates Container-Image für
mehrere Plattformen ab.

Der Veröffentlichungsjob verwendet die geschützte Umgebung `suprowire-release`
und den Schlüssel `SUPROWIRE_RELEASE_KEY`. Er gleicht den öffentlichen
Schlüssel mit `src/bin/suprowire/release.pub` ab. Bewahre den privaten
Schlüssel außerhalb der Arbeitskopie auf. Prüfe die Signatur, die Archive und
das Image, bevor du den zugehörigen Server bereitstellst. Laufende verwaltete
Clients [übernehmen die Serverversion](./upgrade.md).

Nach dem erfolgreichen Abschluss von **Release** veröffentlicht der
[Pages-Workflow](https://github.com/supronivelo/suprowire/actions/workflows/website.yml)
die Dokumentation und die Website aus dem Commit der signierten Version.
Prüfe beide Ergebnisse. Bei Bedarf kannst du den Workflow auf `main`
[manuell starten](https://github.com/supronivelo/suprowire/blob/main/web/README.md#publish-the-website).
Die Veröffentlichung einer Version stellt keinen Server bereit.
