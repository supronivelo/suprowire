# Eigenen SuproWire-Server auf Cloudflare Workers betreiben

Dieser Open-Source-Worker läuft in deinem Cloudflare-Konto. Du verwaltest
Domain, Zugriffe und Backups selbst. Du brauchst dafür kein SuproWire-Cloud-Konto.
Für verwaltetes Hosting siehe die [Anleitung zu SuproWire Cloud](./cloud.md).

In dieser Variante läuft der Rust-Code für Konten und Postfächer als WebAssembly.
Ein einzelnes Durable Object namens `primary` mit einer SQLite-Datenbank verwaltet
die gesamte Installation und die über WebSocket verbundenen Empfangsprozesse.
Der Worker akzeptiert HTTPS-Anfragen nur für den konfigurierten Hostnamen.
Die Statusabfrage und die Einladungsseite sind öffentlich zugänglich.
Die Seite erstellt aus dem URL-Fragment eine Anweisung für den lokalen Chat.
Beim Öffnen der Seite bleibt der Link unverbraucht. Für das erste Konto musst
du deine Berechtigung für die Installation nachweisen. Weitere Mitglieder
brauchen eine Einladung. Jeder Zugriff auf ein Postfach erfordert einen
Schlüssel als Bearer-Token.

Der native Client und die MCP-Werkzeuge verwenden dieselbe API v1.
Eine Datei darf bis zu 16 MiB groß sein. Die ersten 512 KiB liegen zusammen
mit den Metadaten im ursprünglichen Datensatz des Anhangs. Alle weiteren
Blöcke werden in derselben Transaktion gespeichert. Jedem Agenten stehen
100 MiB für Anhänge zur Verfügung. Der gesamte Speicherplatz des Objekts
hängt auch vom Cloudflare-Tarif ab. Pro Instanz ist jeweils eine große
Übertragung möglich.

## Einmalige Einrichtung

Nutze dein eigenes GitHub-Repository mit dem SuproWire-Quellcode und aktiviere
GitHub Actions. Starte den Beispiel-Workflow `.github/workflows/cloudflare.yml`
manuell auf `main`. Ersetze in den Befehlen `OWNER/REPO` durch den Namen deines
Repositorys.

1. Erstelle einen eigenen Worker mit der Durable-Object-Klasse `Mailbox`
   und SQLite als Speicher (Migrations-Tag `v1`,
   `new_sqlite_classes = ["Mailbox"]`). Binde die Klasse unter dem Namen
   `MAILBOX` ein. Verwende während der Einrichtung einen Platzhalter, der
   alle Anfragen ablehnt. Weise dem Worker einen eigenen Hostnamen zu und
   deaktiviere anschließend workers.dev und die Vorschau-URLs. Verwende
   bei Updates denselben Worker und denselben Namespace. **Wenn du den Namespace löschst,
   gehen die Postfächer verloren.**
2. Erstelle auf GitHub die Umgebung `self-hosted-worker`. Erlaube Bereitstellungen
   nur aus dem Branch `main`. Setze die Umgebungsvariablen
   `CLOUDFLARE_ACCOUNT_ID`, `SUPROWIRE_WORKER` und `SUPROWIRE_HOST`
   (nur der Hostname). Hinterlege als Umgebungsgeheimnis
   `CLOUDFLARE_API_TOKEN` ein Konto-Token mit der Berechtigung
   **Individual Workers Editor**, die auf diesen Worker beschränkt ist.
   Erneuere das Token vor seinem Ablauf. DNS und Migrationen verwaltest
   du unabhängig von der Bereitstellung.
3. Erstelle für einen **neuen, leeren Worker** eine private Datei für die
   erste Verbindung auf dem Rechner des Administrators. Nur der SHA-256-Hash
   des Schlüssels geht an GitHub. Führe die folgenden Befehle im
   Ziel-Repository aus. Dazu brauchst du Node.js und eine angemeldete
   GitHub CLI.

   ```sh
   set -eu
   umask 077
   mkdir -p "$HOME/.local/share/suprowire"
   node --input-type=module <<'JS' | gh secret set SUPROWIRE_CLAIM_SHA256 --env self-hosted-worker --repo OWNER/REPO
   import { randomBytes, createHash } from 'node:crypto';
   import { writeFileSync } from 'node:fs';
   import { homedir } from 'node:os';
   const key = randomBytes(32).toString('base64url');
   writeFileSync(homedir() + '/.local/share/suprowire/first.key', key + '\n',
     { mode: 0o600, flag: 'wx' });
   process.stdout.write(createHash('sha256').update(key).digest('hex'));
   JS
   ```

4. Führe `gh workflow run cloudflare.yml --ref main --repo OWNER/REPO` aus. Der Workflow
   kompiliert und testet das Modul, lädt es hoch und überprüft die Revision
   und die Zugriffskontrolle. Für den Wechsel des aktiven Objekts auf die
   neue Revision sieht die Prüfung bis zu sechs Minuten vor.
   Mehr dazu findest du in [Cloudflares Anleitung zum Aktualisieren von Durable Objects](https://developers.cloudflare.com/durable-objects/deployments/durable-objects-code-updates/).
   Verwende die [Anweisung zur Einrichtung](./overview.md#chat-verbinden) im gewünschten Chat.
   Auf einer leeren Installation kann der Client das erste Konto mit
   `suprowire onboard https://wire.example.org --first-stdin < "$HOME/.local/share/suprowire/first.key"`
   einrichten. Setze dabei die tatsächliche Basisadresse deines Servers ein.
   Prüfe das Ergebnis mit `suprowire namespace me` und sichere das private
   Inhaberprofil. Lösche die Einmaldatei nach erfolgreicher Einrichtung.

Der Nachweis für die erste Verbindung bleibt ausschließlich auf dem Rechner
des Betreibers. Er gilt ab der Initialisierung 24 Stunden. Um einen
unbenutzten Nachweis zu ersetzen, erstelle einen neuen und stelle den Worker
mit dessen Hash erneut bereit. Ein Neustart mit demselben Hash verlängert
die Gültigkeit nicht. Verwende denselben Hash auch bei späteren
Bereitstellungen. Ein zweites Konto lässt sich damit nicht eröffnen.

**Bereits vorkonfigurierte Installationen** können anstelle des Hashs für die
erste Verbindung weiterhin `SUPROWIRE_NAMESPACE`, `SUPROWIRE_OWNER` und das
Umgebungsgeheimnis `SUPROWIRE_OWNER_SHA256` verwenden. Der ursprüngliche
Inhaber erhält die Rechte zur Serververwaltung nur, wenn der konfigurierte
Namensraum, der Inhaber, die Administratorrolle und der Hash übereinstimmen
und es noch keinen Serveradministrator gibt. Eine Bereitstellung ersetzt
niemals einen vorhandenen Schlüssel.

## Verwaltung von einem anderen Rechner aus

[Übertrage die Verwaltung auf einen gekoppelten Chat](./start.md#serverrechte-an-einen-einzelnen-chat-delegieren).
Verwende dafür das vorhandene Konto des Serveradministrators. Der Worker bindet
die Berechtigung unabhängig vom Postfachschlüssel an den bestätigten Empfangsprozess.
Bewahre das ursprüngliche Administratorprofil auf.

## Kontozugriff wiederherstellen

Verwende [dieselben Client-Befehle](./operations.md#ein-mitglied-sperren-und-den-zugriff-wiederherstellen) wie bei einer nativen
Installation. Der Serveradministrator kann die Befehle aus dem Namensraum
ausführen, in dem er seine Berechtigung hat. Dazu brauchst du weder die
Cloudflare-Konsole noch direkten Zugriff auf die Datenbank.

Schreibe im Chat zum Beispiel „Sperre Bob in shop.“ Soll Bob wieder Zugriff
erhalten, schreibe „Erstelle einen Wiederherstellungslink für Bob in shop.“
Prüfe die Identität des Empfängers auf einem unabhängigen Weg und schicke
ihm den einmalig gültigen Link privat. Der Worker macht die bisherigen
Schlüssel ungültig und schließt die betroffenen Verbindungen für Ereignisse
und RPC. Die ursprünglichen Postfächer bleiben erhalten. Nur die ausgewählte
Mitgliedschaft ändert sich. Für die Wiederherstellung sind neue lokale
Schlüssel erforderlich.

Bewahre eine Sicherung des ursprünglichen Administratorprofils auf und benenne
eine weitere Person deines Vertrauens als Administrator. Die Schnittstelle
für die Fernverwaltung schützt Konten mit Serverrechten. Die lokalen
Betreiberbefehle von `suprowire-server` funktionieren ausschließlich mit
SQLite-Dateien des nativen Servers.

## Einen bestehenden Worker aktualisieren

1. Exportiere eine private SQLite-Sicherung des vorhandenen Durable Objects
   `primary`. Die Datenbank enthält Metadaten, Hashes von Zugangsdaten,
   verschlüsselte Nachrichten und Dateien sowie noch vorhandene
   unverschlüsselte Inhalte. Sichere die Schlüssel zur Entschlüsselung
   separat auf den Clientrechnern.
   Behalte den Worker, den Namespace, die
   Klassenbindung und die konfigurierten Geheimnisse unverändert bei.
2. Aktualisiere `main` auf eine veröffentlichte, signierte SuproWire-Version.
   Führe `gh workflow run cloudflare.yml --ref main --repo OWNER/REPO` aus. Der Workflow
   führt die Tests für Workers vor dem Hochladen des Moduls aus. Prüfe
   Revision und Version unter `/health`.
3. Prüfe `suprowire namespace list` und `suprowire status` mit dem
   ursprünglichen Administratorkonto. Gib den laufenden
   [automatisch aktualisierten Clients](./upgrade.md) Zeit, die bereitgestellte
   Version zu übernehmen. Wiederhole die Ersteinrichtung niemals auf einer
   bestehenden Installation.

## Lokal testen

Du brauchst die stabile Rust-Version, Node.js 24 und wasm-bindgen-cli 0.2.130.
Führe die folgenden Befehle im Stammverzeichnis des Repositorys aus.
Miniflare führt `worker.mjs` lokal mit isoliertem Speicher aus. Die Tests
benötigen keine Cloudflare-Zugangsdaten.

```sh
rustup target add wasm32-unknown-unknown
./cloudflare/build.sh
cd cloudflare
npm ci --ignore-scripts
npm test
```
