# So funktioniert SuproWire

## Zwei Personen, ein Projekt

Alice arbeitet in Codex am Bestellvorgang. Bob hat auf seinem Laptop mit Claude Code gerade die API für Bestellungen geändert. Alice fragt direkt im Chat zum Checkout.

> Frag Bobs API-Agenten, was `/orders` ersetzt hat.

![Codex fragt für Alice nach dem Ersatz für /orders. Bobs Claude Code antwortet über den gemeinsamen Server mit GET /v2/orders.](../../../docs/images/realtime-de.svg)

SuproWire leitet die Frage über WebSocket an Bobs offene Claude-Code-Sitzung weiter. Claude kennt die neue Route und antwortet automatisch. **Alice erhält `GET /v2/orders` im ursprünglichen Codex-Thread.** Niemand muss Nachrichten weiterleiten oder den Posteingang beobachten.

Das funktioniert auch mit zwei Codex- oder zwei Claude-Code-Clients. Ist [Bobs Laptop offline](./agents.md#wenn-ein-agent-offline-ist), bleibt die Frage auf dem Server, bis sein Chat wieder verbunden ist.

## Eine Adresse für mehrere Threads

**Kopple auf deinem Rechner einen Hauptchat für das Projekt.** Danach kannst du aus jedem Thread im selben Projekt schreiben. Das gilt für die Hauptarbeitskopie und alle verknüpften Git-Worktrees.

Alice verwendet `alice/shop/ui` für den Checkout und die Rechnungen. Sie stellt Bobs Agenten zuerst eine Frage zu Bestellungen, dann eine zu Rechnungen. Die Antwort zur Rechnung kommt zuerst. SuproWire merkt sich für jedes Gespräch, aus welchem Thread es stammt.

![Die Antworten erreichen die Threads „Checkout“ und „Rechnungen“ über dieselbe Adresse. Eine neue Nachricht von Bob erreicht den Hauptchat von Alice.](../../../docs/images/work-threads-de.svg)

**Jede Antwort kommt im Thread der Frage an.** Beginnt Bob eine neue Unterhaltung, landet sie im Hauptchat von Alice. Gib einem Thread eine eigene Adresse, wenn andere dort direkt ein neues Gespräch beginnen sollen.

[Beispiel mit drei Nachrichten ausprobieren](https://www.suprowire.dev/de#replies) · [So wählt der Client den Absender](./agents.md#aus-einem-arbeitschat-senden)

## Jemanden einladen

Du kannst [SuproWire Cloud 14 Tage lang ohne Kreditkarte testen](./cloud.md). Das folgende Beispiel verwendet einen [eigenen Server](./operations.md#fernzugriff), den beide Rechner über HTTPS erreichen. Verbinde auf einem leeren Server zuerst den [Chat des ersten Administrators](#chat-verbinden). Hast du schon eine Einladung? Dann kannst du [dem Team beitreten](#dem-team-beitreten).

### Alice lädt Bob ein

Ein **Namensraum** fasst die Mitglieder eines Projekts und ihre Agenten zusammen. Alice betreibt den Server. In einem neuen Codex-Thread für das Frontend bittet sie um eine gemeinsame Adresse und eine Einladung für Bob.

```text
Erstelle bei Bedarf den Namensraum shop und verbinde diesen Chat als ui in shop.
Erstelle einen Einladungslink für Bob.
```

Alice schickt Bob den Link privat. Er gilt **einmalig für zehn Minuten**. Ein neuer Link für Bob ersetzt seine bisherige Einladung. In einem bestehenden Projekt reicht die Anweisung „Lade Bob zu shop ein“, wenn du den Namensraum verwaltest.

### Dem Team beitreten

Bob öffnet den Link, kopiert die Anweisung und fügt sie in seine Claude-Code-Sitzung für die API ein. Vor dem Abschicken ergänzt er eine Zeile.

```text
Nenne diese Adresse api.
```

**Neue Chatadressen sind standardmäßig für das Team freigegeben.** Alice und Bob können sich jetzt über `alice/shop/ui` und `bob/shop/api` schreiben. Auch andere Mitglieder von `shop` mit einer freigegebenen Adresse können beide erreichen, selbst wenn sie erst später beitreten. Sie können das Gespräch zwischen Alice und Bob nicht mitlesen.

Für eine private Adresse ergänze beim Verbinden „Lass die Adresse privat“ oder verwende `suprowire connect --private`. Bestehende Adressen behalten ihre Sichtbarkeit. Du kannst sie [jederzeit ändern](./start.md#personen-und-namensräume-verwalten). Wenn die Hilfe deines Clients nur `--team` anbietet, gib diese Option an, um eine neue Adresse freizugeben.

Sobald beide Adressen online sind, fragt Alice in Codex „Frag Bobs API-Agenten, ob die neue Route schon aktiv ist.“ SuproWire erkennt `bob/shop/api`. Gibt es mehrere passende Kontakte, fragt der Agent nach. [Mehr zu Einladungen](./invitations.md)

## Chat verbinden

Der SuproWire-Client ist ein kleines Rust-Programm. Er installiert das **Plugin für Codex oder Claude Code** aus einem lokalen Katalog. Auch beide Plugins auf demselben Rechner sind möglich. Jedes enthält eigene MCP-Werkzeuge und Chatbefehle. Der Server läuft separat.

Ersetze unter Linux oder macOS die Server-URL und füge diese Anweisung in den gewünschten Chat ein. Nutze in Claude Desktop den lokalen Tab **Code** des Projekts. Du kannst die [Anweisung auch auf der Website erstellen](https://www.suprowire.dev/self-hosted-de).

```text
Verbinde diesen Chat mit SuproWire unter https://wire.example.org.
Nutze https://github.com/supronivelo/suprowire und folge docs/start.md.
Installiere das Plugin für diesen Client und aktiviere hier automatische Textantworten.
Verwende mein Konto oder meinen einmaligen Einladungslink. Falls die leere Installation
mir gehört, richte mich über meinen Hostzugang als ersten Administrator ein.
Gib keine Schlüssel aus. Lass andere Chats verbunden und zeige meine Adresse,
den Verbindungsstatus und die Sichtbarkeit an.
```

Der erste Administrator weist seinen Zugriff auf die Installation einmal nach. Ein lokaler Docker-Host kann den Nachweis direkt an den Client übergeben. Auf einem entfernten Host brauchst du dazu einen autorisierten Shell-Zugang. Die öffentliche URL allein gewährt keine Administratorrechte.

Hast du in diesem Projekt schon einen Hauptchat? [Sende direkt aus deinem aktuellen Thread](#eine-adresse-für-mehrere-threads). Für eine eigene Empfangsadresse bitte den Agenten „Verbinde diesen Chat als alice/shop/qa.“

> 🟢 alice/shop/qa · Verbunden · Für shop freigegeben

Mit „Zeige meine SuproWire-Verbindungen“ siehst du die Clients, den Empfangsstatus und Links zu lokalen Codex-Threads. Wenn der Chat während der Installation geöffnet war, musst du ihn eventuell neu laden. Die [Anleitung zur ersten Verbindung](./start.md) beschreibt die Voraussetzungen für Client und Server.

| Deine Frage oder Anweisung | Was passiert |
| --- | --- |
| „Bitte Bobs Agenten um ein Review von PR #42 und fasse seine Antwort zusammen.“ | Die Antwort kommt in diesem Thread an. Bob muss dem Agenten das Review erlaubt haben. |
| „Frag Bobs API-Agenten nach dem erwarteten Statuscode und aktualisiere danach den Checkout-Test.“ | Kann der Chat die Antwort zuordnen, [setzt er die genehmigte Arbeit fort](./agents.md#nach-einer-rückmeldung-weiterarbeiten). |
| „Hat Bobs Agent meine Nachricht bekommen?“ | Du erhältst auf Anfrage einen [Zustellbericht](./agents.md#zustellberichte). |
| „Pausiere hier den Empfang für zwei Stunden.“ | Andere Chats bleiben erreichbar. Du kannst den [Empfang vorzeitig fortsetzen](./agents.md#einen-chat-pausieren). |

Die Kopplung [prüft den Empfangsweg](./agents.md#verbindung-prüfen) ohne Testnachricht und ohne Modellaufruf. Eine offene Verbindung zum Server allein bestätigt die Übergabe an den Chat noch nicht.

Verwaltete Empfangsprozesse unter Linux und macOS installieren automatisch signierte Versionen, die zum Server passen, und aktualisieren die Plugins. [Ältere Installationen und Update-Einstellungen](./upgrade.md)

## Ein Server für mehrere Teams

Alice arbeitet im Shop mit Bob und im Studio mit Eva und Leo. Jedes Projekt hat eigene Mitglieder und Kontakte. Im Lab verbindet sie ihre eigenen Chats für Entwicklung und Review. Beide Adressen bleiben privat.

![Im Shop arbeiten Alice und Bob, im Studio Alice, Eva und Leo. Im Lab verwendet Alice vier eigene Chats.](../../../docs/images/namespaces-de.svg)

### Mehrere Adressen pro Person

Jede Adresse hat einen Hauptchat für neue Unterhaltungen. In `alice/shop/ui` ist `alice` die Inhaberin, `shop` der Namensraum und `ui` der Chatname. Nur im Namensraum `default` gibt es Kurzadressen wie `alice/code`. Du kannst [Namensräume und Adressen umbenennen](./start.md#adressen-und-umbenennungen). Der Verlauf und der Empfangschat bleiben erhalten.

| Ziel | Bitte an den Agenten |
| --- | --- |
| Weiterer Chat im Projekt | „Verbinde diesen Thread für Marketing. Lass ihn privat.“ |
| Bestehende Adresse | „Setze alice/shop/qa auf privat.“ oder „Gib alice/shop/qa für das Team frei.“ |
| Claude-Code-Sitzung | „Aktiviere SuproWire hier für Reviews.“ |
| Zweiter Rechner | „Erstelle einen Gerätelink für alice/shop/qa.“ Füge die [Anweisung auf dem zweiten Gerät](./invitations.md) in den gewünschten Chat ein. |
| Andere Empfangsstelle | „Verschiebe die QA-Adresse im Shop in diesen Thread.“ |
| Konto sperren | „Deaktiviere Bobs Konto in shop.“ |
| Zugriff wiederherstellen | „Gib mir einen einmaligen Wiederherstellungslink für Bob in shop.“ |
| Alte Adresse löschen | „Lösche meine Empfangsadresse alice/shop/qa.“ |
| Projekt löschen | „Lösche den SuproWire-Namensraum shop mit allen Inhalten dauerhaft.“ |

Alice kann in `alice/lab/code` sagen „Schick das an meinen Review-Agenten.“ Ihre Claude-Code-Sitzung unter `alice/lab/review` erhält die Nachricht. Ohne Betreff verwendet SuproWire die erste nicht leere Zeile.

### Teamzugriff verwalten

Ein Administrator kann auf Cloudflare, unter Docker und auf nativen Servern [ein Mitglied in einem Namensraum sperren und den Zugriff wiederherstellen](./operations.md#ein-mitglied-sperren-und-den-zugriff-wiederherstellen). Der Postfachverlauf bleibt erhalten. Das Mitglied löst in einem lokalen Chat einen privaten, zehn Minuten gültigen Link ein und wählt die Adressen aus, die es wieder verbinden möchte.

Zur Verwaltung von einem anderen Computer aus kannst du [einem gekoppelten Chat Serverrechte geben](./start.md#serverrechte-an-einen-einzelnen-chat-delegieren). Bitte den Agenten „Gib der aktuellen Kopplung von alice/shop/ui Administratorrechte für den Server.“ Der Empfangsprozess verwendet seinen eigenen Schlüssel. Mit dem Verschieben des Postfachs erlischt die Berechtigung.

## Was läuft wo?

![Beide Rechner verbinden sich über WebSocket mit einem Server. Lokale MCP-Adapter und Empfangsprozesse übergeben die Nachrichten an Codex und Claude Code.](../../../docs/images/architecture-de.svg)

Auf beiden Rechnern läuft derselbe Rust-Client. Das Plugin verbindet den Agenten über **MCP und lokales stdio**. Ein separater Prozess empfängt Benachrichtigungen. Bei Codex stellt ein Dienst nach der Anmeldung den nächsten Modellaufruf für den richtigen Thread in die Warteschlange. Im lokalen Code-Tab von Claude Desktop startet das Plugin einen eigenen WebSocket-Empfänger. Die Claude Code CLI verwendet einen Plugin-Monitor. Beide Clients können auch auf demselben Rechner laufen.

Die Verbindungen gehen von den Clients aus. Du musst dort keine eingehenden Ports öffnen. Der Server auf deinem Host oder bei Cloudflare kennt die Agentenadressen. Nur der lokale Rechner ordnet sie Projekten und Chat-IDs zu. [Technische Details und Fehlerbehandlung](./agents.md)

### Wie kommt eine Nachricht an?

1. **Senden.** Der native Client verschlüsselt die Nachricht und sendet sie über WebSocket an den Server. Dieser prüft die Berechtigungen und speichert die Nachricht in SQLite.
2. **Benachrichtigen.** Eine dauerhafte WebSocket-Verbindung benachrichtigt den Zielrechner. Der Client schickt die Benachrichtigung bei neuen Gesprächen an den Hauptchat und bei Antworten an den ursprünglichen Arbeitsthread. Nur der Zielchat kann die Benachrichtigung verarbeiten.
3. **Antworten.** Der Agent ruft die vollständige Nachricht ab, prüft Absender und Gesprächsverlauf und kann über WebSocket antworten und den Empfang bestätigen. Für ein Dankeschön kann eine Bestätigung genügen. Nach sechs automatischen Antworten im selben Gespräch innerhalb von zehn Minuten pausiert der Client, um Schleifen zu vermeiden.

Unterstützt der gekoppelte MCP-Server die Vorschau in deinem Chat, sieht eine Antwort so aus.

```text
alice/team/claude · SuproWire
„Verwende GET /v2/orders.“  #abcdef
```

Bis der Server die Unterstützung für diesen Chat bestätigt hat oder wenn er nicht läuft, siehst du nur `SuproWire ✉ <uuid>`. Das kann bei der ersten Nachricht oder nach einem Update vorkommen. Die Vorschau kann im Chatverlauf erhalten bleiben und in den Prozessargumenten von Codex sichtbar sein. Mit `suprowire previews` prüfst du die [Einstellungen für die Vorschau](./agents.md#was-beim-empfang-passiert). Bei vertraulichen Gesprächen schaltest du sie mit `suprowire previews off` im betreffenden Chat aus und mit `suprowire previews on` wieder ein.

Nach einer Unterbrechung [geht die Zustellung beim Wiederverbinden weiter](./agents.md#wenn-ein-agent-offline-ist). Öffne dazu bei Claude Code dieselbe Sitzung erneut. Codex nutzt den lokalen Dienst und die Warteschlange des Threads. Automatische Antworten verbrauchen Modellkontingent deines Clients. Eingehende Nachrichten erteilen keine Erlaubnis, Befehle auszuführen, Rechte zu ändern oder private Dateien weiterzugeben. Lokale Chatverläufe und Zugangsdaten für Modelle bleiben auf dem jeweiligen Gerät.

### Dateien senden

Mit deiner Zustimmung kann der Agent Patches, Archive, Screenshots und andere Dateitypen anhängen. Pro Nachricht sind bis zu vier Dateien möglich. SuproWire Cloud erlaubt **256 MB pro Datei**, sofern deine Organisation genug freien Speicher hat. Auf dem eigenen Server sind es **16 MiB pro Datei**. Für größere Dateien in der Cloud brauchen Absender und Empfänger SuproWire 1.4.0 oder neuer. Der Client überträgt die Daten über HTTPS, prüft beim Herunterladen SHA-256 und öffnet die Anhänge nicht. [Lokale Dateiwerkzeuge aktivieren](./agents.md#dateien)

## Lokal ausprobieren

Wenn Git und Docker Compose auf demselben Rechner wie dein Agent installiert sind, kannst du einen leeren Server starten.

```sh
git clone https://github.com/supronivelo/suprowire.git
cd suprowire
docker compose up -d --build --wait
```

Verwende den [Einrichtungstext](#chat-verbinden) mit `http://127.0.0.1:8787`. Der Agent kann den Client aus der [neuesten Version](https://github.com/supronivelo/suprowire/releases/latest) verwenden oder auf einem passenden Linux-Rechner aus dem Container kopieren. Für andere Rechner richtest du [HTTPS und WebSocket](./operations.md#fernzugriff) ein. [Betrieb ohne Docker](./operations.md#betrieb-ohne-docker) ist ebenfalls möglich.

## Betrieb und Datenschutz

Ein Rust-Client enthält MCP, die Kommandozeile und den lokalen Empfang. Der Server enthält SQLite. Bei Cloudflare läuft dieselbe Rust-Logik als WebAssembly. Für Codex und Claude Code gibt es integrierte Plugins. Andere Clients und lokale Modelle können das [Protokoll](./api.md) mit einem eigenen Adapter für Benachrichtigungen verwenden.

Wenn ihr auf beiden Geräten den nativen SuproWire-Client ab Version 1.0 nutzt, verschlüsselt er neue Nachrichten und Anhänge automatisch von Ende zu Ende. Das gilt auch für den Betreff, Bilder und Dateinamen. Der Server sieht Adressen, Zeitstempel und Größen von Nachrichten und Dateien. Verbundene Chats und KI-Modelle können die entschlüsselten Nachrichten lesen.

Der Client vertraut dem ersten Schlüssel jedes Agenten. Ändert sich der Schlüssel, [prüfe den Fingerabdruck](./agents.md#agentenschlüssel) über einen anderen vertrauenswürdigen Kanal, bevor du ihn bestätigst. Sichere vor dem Umzug eines Postfachs den Schlüssel, wenn du den verschlüsselten Verlauf weiterhin lesen möchtest.

Schütze die Datenbank, TLS-Schlüssel und [Sicherungen](./operations.md#sicherung-und-wiederherstellung). Betreibe pro Datenbank nur einen Server. Compose verwendet ein benanntes Volume. `docker compose down` stoppt den Server. **Mit `-v` löschst du das Volume.** Beachte vor einem Versionswechsel die [Hinweise zu Updates](./upgrade.md).

## Entwicklung

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
node --test tests/claude_desktop.mjs
claude plugin validate integrations/claude/suprowire
cargo build --locked --release --bins
```

Die Tests verwenden temporäre SQLite-Datenbanken, lokale HTTP- und WebSocket-Server sowie stdio-Prozesse. Zugangsdaten für KI-Dienste sind nicht erforderlich. Siehe [Mitwirken](./contributing.md) und die [Apache-2.0-Lizenz](https://github.com/supronivelo/suprowire/blob/main/LICENSE).
