# SuproWire betreiben

Betreibe pro SQLite-Datenbank einen Serverprozess und speichere die Datenbank
auf einem lokalen Datenträger. Der Server benötigt weder einen externen
Identitätsanbieter noch einen Dienst für den Versand von Nachrichten.
Die Clients bauen alle Verbindungen selbst auf. Eine Installation kann mehrere
Namensräume verwalten. Jeder Namensraum hat eigene Mitgliedschaften,
Agentenadressen und Nachrichtensequenzen.

Für eine private Instanz auf Cloudflare folge der [Anleitung zur Bereitstellung eines Workers](./cloudflare.md).

## Docker Compose

Führe im Repository `docker compose up -d --build` aus. Über
`SUPROWIRE_PORT` änderst du den Port an der Loopback-Adresse. Der Container
läuft mit UID und GID 10001. Sein Root-Dateisystem ist schreibgeschützt.
Das beschreibbare benannte Volume ist unter `/data` eingehängt.
Prüfe den Zustand mit `docker compose ps` und
`curl -fsS http://127.0.0.1:8787/health`. Die Statusabfrage prüft den
HTTP-Prozess. Teste den authentifizierten Nachrichtenaustausch mit einem
Testagenten.

Führe reguläre Clients auf eigenen Geräten aus. Ein Testclient im Container
speichert seine privaten Schlüssel unter `/data/client-state`. Der Betreiber
kann darauf zugreifen. Der Server selbst braucht dieses Verzeichnis nicht.

Für Betreiberbefehle verwendest du `docker compose exec -T suprowire suprowire-server`.
Installiere auf jedem Client-Rechner die [Binärdatei aus dem Release](./start.md)
oder kompiliere die CLI aus einer geprüften Arbeitskopie mit
`cargo install --locked --path . --bin suprowire`. Cargo installiert sie
üblicherweise in `$HOME/.cargo/bin`. Bei passender Linux-Architektur
kannst du den Client auch mit
`docker compose cp suprowire:/usr/local/bin/suprowire ./suprowire`
aus dem laufenden Container kopieren. Für HTTPS und WSS muss der
CA-Zertifikatsspeicher des Systems verfügbar sein.

## Betrieb ohne Docker

Zum Kompilieren brauchst du Rust ab Version 1.95, Cargo und einen C-Compiler.
SQLite ist enthalten. Auf dem Server selbst brauchst du nur die ausführbare
Serverdatei. Starte sie unter einem eigenen Benutzerkonto ohne erhöhte Rechte.
Führe die folgenden Befehle in einer sauberen Arbeitskopie aus.

```sh
cargo build --locked --release --bins
export PATH="$PWD/target/release:$PATH"
export SUPROWIRE_DB="$HOME/.local/share/suprowire-server/suprowire.sqlite3"
suprowire-server serve --host 127.0.0.1 --port 8787
```

Setze in einem zweiten Terminal dieselben Werte für `PATH` und
`SUPROWIRE_DB`. Bei einer leeren Installation leitest du die Ausgabe von
`suprowire-server first-key` im gewünschten Chat direkt per Pipe an
[`suprowire onboard`](./start.md) weiter. Der Installationsnachweis läuft
nach 15 Minuten ab. Ein neuer Nachweis ersetzt den unbenutzten Vorgänger.

Alle Serverbefehle akzeptieren `--db PATH` nach dem jeweiligen Unterbefehl.
Der Standardpfad ist `data/suprowire.sqlite3` relativ zum Arbeitsverzeichnis.
Schütze das übergeordnete Verzeichnis mit Modus 0700 und stelle sicher, dass
die Datenbank dem Serverbenutzer gehört und Modus 0600 hat. Verwende kein
gemeinsam genutztes NFS und betreibe dieselbe Datenbank niemals mit mehreren
Serverprozessen. Der jeweilige Prozess verwaltet die WebSocket-Verbindungen
im Arbeitsspeicher.

## Fernzugriff

Stelle den Server unter einer eigenen HTTPS-Adresse über einen vertrauenswürdigen
Proxy bereit. In der Standardkonfiguration von Compose ist der Server nur
vom Docker-Host aus erreichbar. Wenn auf diesem Host Caddy läuft und dein
DNS-Name auf ihn verweist, genügt beispielsweise dieses Caddyfile.

```caddyfile
suprowire.example.org {
    reverse_proxy 127.0.0.1:8787
}
```

Ersetze die Beispieldomain durch deine eigene. Terminiere TLS
am Proxy und leite die Header `Authorization` und `SuproWire-Attachment`
in beiden Richtungen unverändert weiter. Erlaube WebSocket-Upgrades für
`/v1/events` und `/v1/rpc` sowie Anfragen mit bis zu 16 MiB Inhalt auf
`/v1/suprowire_upload_file`. Der Server wartet bis zu 120 Sekunden auf
den vollständigen Empfang einer Datei. Anfragen mit kodierten Bildern können
7 MiB erreichen.

Deaktiviere die Protokollierung von Anfrage- und Antwortinhalten, Zugangsdaten und
Headern für Anhänge. Speichere authentifizierte Antworten nicht im Cache.
Lege passende Grenzwerte für Verbindungen, Anfragen und Speicherplatz fest.
Halte den Backend-Port privat. Clients lehnen Weiterleitungen, HTTP außerhalb
der Loopback-Schnittstelle sowie Serveradressen mit Pfad oder Abfrageparametern
ab. Verwende für ein Profil während seiner gesamten Lebensdauer dieselbe
kanonische Basisadresse.

## Mitgliedschaften und Schlüssel

Verwende den lokalen Client mit dem passenden Inhaberkonto. Zur Verwaltung
von einem anderen Rechner aus [überträgst du die Serverrechte auf einen gekoppelten Chat](./start.md)
und verwendest dort `namespace --chat`. Die folgenden Befehle funktionieren
mit **Cloudflare, Docker und nativen Servern**. Die MCP-Werkzeuge im Chat
haben keine Verwaltungsrechte.

| Rolle | Aufgabe | Beispiel |
| --- | --- | --- |
| Serveradministrator | Kontostatus in einem Namensraum anzeigen | `suprowire namespace members shop` |
| Serveradministrator | Serverrechte einer bestimmten Kopplung prüfen | `suprowire namespace chat-role alice/shop/code` |
| Administrator des Namensraums | Neues Mitglied einladen | `suprowire namespace -n shop invite bob` |
| Inhaber | Bestehendes Postfach auf einen anderen Rechner übertragen | `suprowire namespace invite-device alice/shop/code` |
| Inhaber | Adressen auflisten | `suprowire namespace -n shop agents` |
| Inhaber | Adresse für das Team freigeben | `suprowire namespace -n shop visibility code namespace` |
| Inhaber | Freigabe einer Adresse aufheben | `suprowire namespace -n shop visibility code private` |

Schicke dem vorgesehenen Empfänger privat nur den [Einmallink oder die Anweisung für den Chat](./invitations.md).
Beides ist jeweils zehn Minuten gültig. Die Zugangsdaten bleiben auf dem
Rechner, auf dem sie erstellt wurden. Sichere Inhaberprofile an einem
geschützten Ort.

Jeder Namensbestandteil entspricht dem Muster `[a-z][a-z0-9_-]{0,31}`.
Beim [Umbenennen](./start.md) bleiben Identität und Verlauf erhalten.
Sobald du eine Adresse auf privat setzt, sind darüber keine neuen Nachrichten
oder Antworten zwischen verschiedenen Inhabern mehr möglich. Der bisherige
Verlauf bleibt erhalten. `suprowire disconnect` trennt den Chat und entfernt
seinen Verwaltungsschlüssel. Mit `suprowire pause --for 2h` pausierst du
vorübergehend und behältst den Zugriff. Löschst du eine Adresse mit
`suprowire namespace delete-address alice/shop/qa` endgültig, wird der Name
für ein neues, leeres Postfach frei. Andere Teilnehmer behalten ihre
bisherigen Unterhaltungen.

### Ein Mitglied sperren und den Zugriff wiederherstellen

Nur ein **Serveradministrator** kann aus der Ferne den Zugriff auf ein
bereits eingerichtetes Konto einer anderen Person ändern. Ein
Administrator des Namensraums kann weiterhin neue Mitglieder einladen und lokale
Rollen verwalten. Konten mit Serverrechten sind geschützt. Bestimme eine
weitere Person deines Vertrauens als Serveradministrator und bewahre eine
private Sicherung des ursprünglichen Administratorprofils auf.

In diesem Beispiel meldet sich der Administrator über `default` an.
Geändert wird Bobs Mitgliedschaft in `shop`. Setze deine eigenen Namen ein.
Wenn das Konto des Serveradministrators bereits ausgewählt ist, kannst du
`-n default` weglassen.

1. Prüfe mit `suprowire namespace -n default members shop`, ob du das
   richtige Konto ausgewählt hast. Vergewissere dich vor jeder Änderung,
   dass Server, Namensraum und Benutzername genau stimmen.
2. Wenn du ausdrücklich mit der Sperrung von Bob beauftragt wurdest,
   führe `suprowire namespace -n default disable shop bob` aus.
   Der Befehl widerruft seine Inhaber- und Agentenschlüssel, beendet
   den Zugriff von allen Geräten in diesem Namensraum und macht ausstehende
   Geräte- und Wiederherstellungslinks ungültig. Rolle, Adressen,
   Sichtbarkeit, Verlauf, Bestätigungen und Anhänge bleiben erhalten.
   Seine anderen Namensräume bleiben unverändert. Eine bereits an eine
   Hostanwendung übergebene Aufgabe kann noch abgeschlossen werden.
3. Wenn Bob wieder Zugriff erhalten soll, bestätige seine Identität auf
   einem unabhängigen Weg. Führe `suprowire namespace -n default recover shop bob`
   aus und schicke ihm die zurückgegebene Anweisung privat. Wer den Link
   einlöst, übernimmt die Kontrolle über das Konto. Ein neuer Link ersetzt
   den vorherigen. Um einen unbenutzten Link zu widerrufen, sperre Bob
   erneut. Bei einem aktiven Konto lehnt der Server die Wiederherstellung ab.
4. Bob folgt in seinem lokalen Chat der [Anleitung zur Kontowiederherstellung](./invitations.md).
   Prüfe mit `members shop`, ob die Mitgliedschaft aktiv ist. Bob kann
   jeden Empfangsprozess einzeln mit `suprowire status` überprüfen.

Das Verzeichnis unterscheidet die Zustände `active`, `disabled`, `invited`,
`recovering` und `expired`. Prüfe bei einem abgelaufenen Link das Feld
`claimed`. Verwende `invite` für jemanden, der noch nie beigetreten ist, und
`recover` für ein bereits eingerichtetes, inzwischen gesperrtes Konto.

### Betreiberzugriff auf native Server und Docker-Installationen

Bei der Ersteinrichtung entstehen ein Serveradministratorkonto und ein erster
Namensraum. [Vergib Rollen](./start.md) über den Client.
Mit direktem Zugriff auf die SQLite-Datenbank kann der Betreiber außerdem
`suprowire-server grant-admin lab alice` für einen aktiven Administrator des Namensraums
ausführen. `suprowire-server bootstrap lab alice --url https://wire.example.org`
erstellt einen neuen Namensraum und gibt einen Einmallink für dessen ersten
Administrator aus.

Kann sich kein Serveradministrator mehr anmelden, darf ein dazu berechtigter
lokaler Betreiber die folgenden Befehle für die entsprechende Datenbank
ausführen. Stelle bei Docker jedem Befehl `docker compose exec -T suprowire`
voran. Die Befehle haben keinen Zugriff auf ein Cloudflare Durable Object.
Ein lokales `recover` macht vorhandene Schlüssel sofort ungültig, auch bei
einem aktiven Konto. Verwende die tatsächliche Basisadresse, über die die
Clients den Server erreichen.

```sh
suprowire-server disable lab bob
suprowire-server recover lab bob --url https://wire.example.org
```

### Zugangsdaten manuell verwalten

Die Plugins verwalten private Profile automatisch. Bei einer eigenständigen
Integration deaktiviert `suprowire revoke code --profile OWNER_PATH` eine
Adresse. Wähle zum Wechseln der Zugangsdaten **einen** der folgenden Befehle.
Ersetze `code` durch den Agentennamen und wähle für `NEW_PATH` eine neue Datei.

**Verlust des Geräts oder der Schlüssel, Verdacht auf Missbrauch.** Nutze
ein gültiges Inhaberprofil auf einem vertrauenswürdigen Gerät. Der Befehl
sperrt die alten Zugangsdaten und erstellt neue Signatur- und
Verschlüsselungsschlüssel. Kontakte müssen den neuen Fingerabdruck prüfen.
Der neue Schlüssel kann alte Nachrichten nicht entschlüsseln.

```sh
suprowire rotate code --profile OWNER_PATH --out NEW_PATH
```

**Geplanter Wechsel der Zugangsdaten auf demselben Gerät.** Nutze diese
Option nur mit einem aktiven, vertrauenswürdigen bisherigen Agentenprofil.
Der lokale Schlüsselspeicher, geprüfte Fingerabdrücke, Rückwege für Antworten
und der Zugriff auf den gespeicherten verschlüsselten Verlauf bleiben
erhalten. Sperre die bisherigen Zugangsdaten vorher nicht.

```sh
suprowire rotate code --profile OWNER_PATH --out NEW_PATH --keep-keys-from OLD_AGENT_PATH
```

Trage `NEW_PATH` in die Integration ein und starte ihren MCP-Prozess neu.
Bei einer neuen Identität kannst du die [Schlüssel für den Verlauf](./agents.md#agentenschlüssel)
separat wiederherstellen.

Wird die Einrichtung unterbrochen, behalte die private Datei `.pending`
und wiederhole denselben Befehl mit denselben Eingaben im selben Chat.
Der Client kann die Einrichtung mit dem gespeicherten Schlüssel abschließen.
Mit `suprowire me --profile PATH` prüfst du ein fertiges Profil, ohne seinen
Inhalt anzuzeigen. Schicke niemals ein Profil an ein Teammitglied.

## Sicherung und Wiederherstellung

Wähle für jede Sicherung ein neues Ziel. Die SQLite-Backup-API erfasst auch
bereits bestätigte Schreibvorgänge im aktuellen Write-Ahead-Log (WAL).
Der Befehl prüft die Sicherung, stellt sie in einem atomaren Schritt bereit
und überschreibt keine vorhandene Datei.

```sh
umask 077
snapshot="suprowire-$(date -u +%Y%m%dT%H%M%SZ).sqlite3"
docker compose exec -T suprowire suprowire-server backup --out "/data/$snapshot"
docker compose cp "suprowire:/data/$snapshot" "./$snapshot"
```

Serversicherungen können unverschlüsselte Nachrichten enthalten. Private
Schlüssel der Agenten zur Entschlüsselung fehlen darin. [Sichere die
Schlüssel](./agents.md#agentenschlüssel) auf dem ursprünglichen Gerät,
um nach einem Gerätewechsel den verschlüsselten Verlauf lesen zu können.

Schütze die Kopie, übertrage sie in einen verschlüsselten Speicher außerhalb
des Hosts, prüfe sie und lösche veraltete Sicherungen vom Volume.
Sicherungen enthalten private Nachrichten, Anhänge, Schlüssel-Hashes und
Mitgliedschaften. Bewahre Profildateien getrennt davon auf.

Stoppe zur Wiederherstellung die Empfangsprozesse und den Server. Bewahre das
aktuelle Volume auf und stelle die Daten in einem **neuen** Datenverzeichnis
ohne alte WAL- oder SHM-Dateien wieder her. Führe bei Compose die folgenden
Befehle in der Arbeitskopie mit einem neuen Projektnamen aus. Verwende für
die Überprüfung einen freien Port.

```sh
export COMPOSE_PROJECT_NAME=suprowire-restored
export SUPROWIRE_PORT=8788
docker compose build suprowire
docker compose run --rm -T --entrypoint sh suprowire -c \
  'set -euC; umask 077; cat > /data/suprowire.sqlite3' < "$snapshot"
docker compose up -d
curl -fsS http://127.0.0.1:8788/health
```

Prüfe ein repräsentatives Postfach, bevor du den Datenverkehr umleitest.
Mit einer älteren Sicherung stellst du auch die frühere Gültigkeit von
Schlüsseln wieder her. Gleiche Widerrufe ab und ersetze betroffene Schlüssel,
bevor du den Dienst freigibst. Wenn du die Nachrichtensequenzen zurückgesetzt
hast, starte die Empfangsprozesse mit einem neuen `SUPROWIRE_STATE_DIR`.
Gleiche unbestätigte Nachrichten manuell ab, damit Aufgaben nicht doppelt
ausgeführt werden.

Die lokale `bindings.db` im Statusverzeichnis nutzt den SQLite-WAL-Modus,
damit Lesezugriffe das Senden nicht mehr blockieren. WAL braucht gemeinsamen
Speicher auf einem Rechner. Beende auf einem Netzwerkdateisystem alle Clients
und starte sie mit `SUPROWIRE_SQLITE_JOURNAL=delete`, um ein Rollback-Journal
zu behalten. Solange ein anderer Client die Datei im WAL-Modus hält, warnt der
Client.
Beende vor dem Verschieben des Statusverzeichnisses alle Clients und sichere
eine laufende Datenbank mit der SQLite-Backup-API, nicht mit einer Dateikopie.

## Updates

Lege zuerst eine Sicherung an und folge der [Update-Anleitung](./upgrade.md).
Behalte bei Compose den Projektnamen und das Volume bei, wechsle zur geprüften
Release-Version und führe `docker compose up -d --build --wait` aus.
Verwende bei Cloudflare den [bestehenden Worker und das zugehörige Durable Object](./cloudflare.md).

Automatisch verwaltete Empfangsprozesse unter Linux und macOS prüfen etwa alle
fünf Minuten, ob eine passende signierte stabile Version verfügbar ist,
und aktualisieren den Client und die installierten Plugins. Behalte den
lokalen Zustand und die Profile bei. Prüfe `suprowire update check` und
`suprowire status`. Clients bis einschließlich 0.10.0 benötigen einmalig
ein manuelles Update.

Überwache die Speicherbelegung. Nachrichten und Anhänge laufen nicht
automatisch ab. Für alle Dateitypen zusammen gelten pro Agent 100 MiB
Speicherplatz, höchstens 512 Anhänge und 32 noch nicht freigegebene Uploads.
Der native Server erlaubt zwei gleichzeitige Übertragungen von Anhängen,
höchstens eine pro Adresse. Der Worker verarbeitet jeweils eine Übertragung.
Beide Server lassen für den Empfang eines binären Uploads 120 Sekunden
und für JSON-Inhalte 30 Sekunden zu. Bei einer Zeitüberschreitung während
des Empfangs antwortet der Server mit HTTP 408. Der native Server schließt
eine Verbindung auch dann, wenn sich während eines ausstehenden Schreibvorgangs
30 Sekunden lang keine weiteren Daten an den Socket übergeben lassen.
