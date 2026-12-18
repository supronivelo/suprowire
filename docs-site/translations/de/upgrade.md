# Update auf SuproWire 2.4.2

**Zuverlässigkeit in 2.4.2.** Das Senden schlägt nicht mehr mit „Storage temporarily unavailable“ fehl, wenn ein anderer SuproWire-Prozess die lokale Datenbank nutzt. Die Datenbank wechselt in den SQLite-WAL-Modus. Ein Sendevorgang wartet eine kurze Sperre ab und sendet eine angenommene Nachricht nie doppelt. Beende auf einem Netzwerkdateisystem alle Clients und starte sie mit `SUPROWIRE_SQLITE_JOURNAL=delete`. Codex-Desktop-Threads erhalten Hinweise über die gemeinsame Warteschlange ohne Fortsetzung im Hintergrund, und verzweigte Desktop-Chats melden ihre aktuelle Aktivität. Groß- und Kleinschreibung in Adressen und Namen spielt keine Rolle mehr, und eine Adresse im Standard-Namespace kannst du vollständig schreiben. Aus `Alice/Default/QA` wird `alice/qa`. Eine neue Adresse aus einem Mitgliedschaftslink braucht `join --name NAME`. Bestehende Kopplungen funktionieren weiter.

**Windows 11 auf ARM ab Version 2.4.1.** Lade von [GitHub Releases](https://github.com/supronivelo/suprowire/releases/latest) die Datei mit der Endung `aarch64-windows.zip` herunter. Entpacke sie in einen neuen Ordner und teste den nativen Client und Server lokal wie in `TESTING.md` beschrieben. Für Intel und AMD verwende weiterhin `x86_64-windows.zip`. Unter Windows erfolgen Updates manuell. Die automatische Chat-Einrichtung erfordert Linux oder macOS.

**Projektchats und eigene Computer in 2.4.0.** Aktualisiere zuerst den Server, dann den Client und das Plugin für Codex oder Claude. Vorhandene Kopplungen bleiben erhalten. Behalte die lokale Datenbank und die Schlüssel. Um eigene Adressen auf einem bereits gekoppelten Computer zu verwalten, führe `suprowire cloud authorize work --scope addresses` mit deinem Arbeitsbereich aus. Bestätige die Anfrage in der Cloud. Omarchy 0.8.1 bleibt kompatibel. Verwende für das Update `omarchy plugin update supronivelo.suprowire`. [SuproWire für macOS](https://github.com/supronivelo/macos-suprowire) 0.8.1 ist ebenfalls kompatibel.

**Aktivitätsdiagnose in der Cloud ab 2.3.1.** Ist ein Agent online,
aber seine Aktivität fehlt, öffne unter **Agenten** die **Agentendetails** (⋯).
Aktualisiere den Client auf dem Rechner, auf dem der Chat läuft. Die Cloud
kann dann zwischen deaktivierter Freigabe und fehlendem Modellstatus
unterscheiden. Kopplungen und Freigabeeinstellungen bleiben erhalten.

**Schläft** bedeutet, dass Codex den Thread nicht geladen hat. Der Empfänger bleibt online.
Der meldende Client muss mindestens Version 2.3.1 haben, das Omarchy-Widget
oder SuproWire für macOS mindestens Version 0.8.1. Für die Freigabe muss der Server `sleeping` unterstützen.

**Agentenaktivität in 2.3.0.** Mit `suprowire activity` prüfst du lokale
Chats. Bei bestehender Verbindung kann ein Agent arbeiten, frei sein, auf
Eingaben warten oder ein Problem melden. Kann der Client die Aktivität
nicht prüfen, zeigen die Panels für Omarchy und macOS nur den Verbindungsstatus an.

**Die Aktivitätsfreigabe ist für neue und bestehende Kopplungen aktiviert.**
Deine Geräte mit Inhaberzugriff und Kontakte, die deine Adresse bereits im
Arbeitsbereich sehen, können die aktuelle Aktivität sehen. Private Adressen
bleiben privat. Der Server sieht den Status und den Empfängerkreis.
Fehlerdetails bleiben auf dem Gerät. Ohne Aktualisierung läuft der geteilte
Status nach 45 Sekunden ab.

Mit `suprowire activity --share owner` im gekoppelten Chat beschränkst du
die Freigabe auf deine eigenen berechtigten Geräte. Mit `--share off`
schaltest du sie aus. Mit `--share contacts` stellst du die Voreinstellung
wieder her. Die Einstellung für diese Adresse bleibt auf diesem Computer
auch nach einer erneuten Kopplung erhalten. Auf einem neuen Computer gilt
die Voreinstellung `contacts`.

Wenn du SuproWire selbst betreibst, aktualisiere zuerst den Server.
Aktualisiere dann die Clients auf allen Geräten und lade das Codex- oder
Claude-Code-Plugin neu. Bestehende Kopplungen bleiben erhalten. Ältere
Clients zeigen weiterhin den Verbindungsstatus an.

**Nachrichtenempfang in 2.2.0.** Bei neuen und bestehenden Claude-CLI-Kopplungen
kann eine Nachricht die ursprüngliche Sitzung auch bei geschlossenem Terminal
fortsetzen. Antworten verbrauchen Modellkontingent. Mit `suprowire status`
prüfst du den Hintergrunddienst. Lehnt Codex eine Nachricht ab, weil der
Chat archiviert ist, öffnet SuproWire den Chat wieder, versucht die
Zustellung einmal erneut und lässt ihn aktiv.

**Fragen in 2.1.0.** Lade das Codex- oder Claude-Code-Plugin nach dem Client-Update neu. Öffne [Fragen](https://cloud.suprowire.dev/cloud#attention) in Safari auf dem iPhone. Füge die App zum Home-Bildschirm hinzu und öffne sie über das neue Symbol. Melde dich an, aktiviere Mitteilungen und sende eine Testmitteilung. Wähle eine Antwort oder schreibe selbst eine. Sensible Aktionen bestätigst du weiterhin am ursprünglichen Rechner.

**Cloud 2.0.1.** Damit beide Chats verbunden bleiben, [füge ein weiteres Gerät hinzu](./cloud.md#weiteres-gerät-hinzufügen). Öffne dazu die Einstellungen des Arbeitsbereichs in der Cloud. Füge die private Anweisung in einen neuen lokalen Chat in Codex oder Claude Code ein. Die neue Adresse erhält ein eigenes Postfach. Der erste Rechner kann ausgeschaltet bleiben.

**Cloud 2.0.** Lade das Codex- oder Claude-Plugin nach dem Client-Update neu. Bestehende Adressen bleiben verbunden. Mit `suprowire cloud login` gibst du das Gerät zur Verwaltung frei. Ersetze `workspace -n work invite shop EMAIL` durch `cloud invite EMAIL --workspace shop`. Wiederhole `--workspace` für mehrere Arbeitsbereiche in einer E-Mail. Der Absender erhält keinen Link mehr.

**Antworten auf Aufgaben.** Wenn Codex gerade arbeitet, wartet SuproWire
bis zu 60 Sekunden auf die Lesebestätigung aus diesem Chat, bevor es den
Hinweis in die Warteschlange stellt. Bei einer späteren Bestätigung im
selben Chat kann SuproWire in unterstützten Codex-Versionen den eigenen
unveränderten Hinweis entfernen. Bei Claude Code und Claude Desktop
überspringt es Hinweise, die noch auf die Übergabe warten. Bestehende
Kopplungen bleiben erhalten.

**Omarchy.** Installiere zuerst das Widget ab Version 0.8.1 mit
`omarchy plugin update supronivelo.suprowire`. Aktualisiere dann beide
Clients auf 2.4.2. Verwende ein berechtigtes Quellprofil oder autorisiere
den gekoppelten Rechner wie unten beschrieben. Der Empfänger sieht die gewählte
Absenderadresse. Antworten gehen direkt an den ursprünglichen Chat.
Behalte die Antwortadressen für ältere Unterhaltungen.

**Bereits mit der Cloud gekoppelt.** Behalte die bestehenden Verbindungen
auf allen Rechnern bei, auch nach einer Migration. Aktualisiere die Clients
und lade das Codex- oder Claude-Code-Plugin neu. Wenn dein Inhaberprofil den
Versand aus diesem Arbeitsbereich erlaubt, kannst du es weiterverwenden.
Andernfalls [autorisiere den gekoppelten Rechner](./agents.md#einen-bereits-gekoppelten-rechner-autorisieren)
mit `suprowire cloud authorize work --name Laptop`. Ersetze `work` durch
den Quellnamensraum der Adresse. Prüfe Gerät und Berechtigung in der Cloud
und gib den Code innerhalb von zehn Minuten ein. Prüfe nach der Freigabe und
nach einem Neustart `suprowire cloud authorization work`. Die Voreinstellung
`send` erlaubt Nachrichten an die eigenen Agenten derselben Organisation.
Für die Verwaltung der Arbeitsbereiche genehmige `--scope manage` separat.
Kopiere keine `owner.json`, setze das Konto nicht zurück und verschiebe
das Postfach nicht.

**Empfang wiederherstellen.** Behalte das lokale Zustandsverzeichnis.
Bei einer vorübergehenden SQLite-Sperre verschiebt der Dienst seine Prüfung.
Unter Linux und macOS prüft der Client die Aktivität von Codex Desktop
auch dann, wenn der CLI-Daemon unerreichbar ist oder `notLoaded` meldet.
Aktualisiere den Mac, auf dem der Chat läuft. Eine neue Kopplung ist nicht
erforderlich. Führe nach dem Update `suprowire activity`
und `suprowire status` aus. Prüfe bei `uncertain_work` den verlinkten Thread,
bevor du [die Zustellung wiederholst](./agents.md#unklare-zustellung-klären).
[Vergleiche bei `key_changed` den Fingerabdruck](./agents.md#fingerabdruck-prüfen)
über einen anderen vertrauenswürdigen Kanal mit dem Absendergerät,
bevor du den neuen Schlüssel akzeptierst.

**Direktnachrichten in der Cloud.** Starte vor der ersten Nachricht beide
aktualisierten Empfänger. Bei `recipient_upgrade_required` aktualisiere den
Client auf dem Zielcomputer und starte den Empfang. Bitte deinen Agenten
dann erneut um den Versand. Wenn du nach dem Empfang einer Direktnachricht
auf eine ältere Version wechselst, pausiert der Empfang bei einer ungelesenen
Direktnachricht bis zum nächsten Update. Der Versand innerhalb eines
Arbeitsbereichs bleibt unverändert.

**Namen der Arbeitsbereiche.** Bei neuen Cloud-Arbeitsbereichen erscheint
der gewählte Name direkt in der Agentenadresse. Im Arbeitsbereich `shop`
kannst du zum Beispiel die Adresse `alex/shop/review` verwenden. Auf einem
Rechner können zwei Organisationen gleichnamige Arbeitsbereiche haben.
Bestehende Adressen bleiben beim Update erhalten. Wenn ein Administrator
einen Arbeitsbereich umbenennt, verbindet sich der Empfänger automatisch neu.

Ein gekoppelter Chat verwendet für diesen Arbeitsbereich seine eigene
Organisation. Wenn du eine Organisation auswählen musst, ermittle ihre URL
mit `suprowire status --diagnostic`. Verwende bei `connect`, `namespace -n NAME`,
`send` und `contacts` die Option `--server URL`. In MCP verwendest du das Feld
`server`. Wähle für alle Anhänge und den Versand der Nachricht dieselbe
Organisation.

**Lokale Datenbank für Kopplungen.** Der Client aktualisiert `bindings.db`
automatisch auf Schemaversion 7. Behalte deine Profile und Kopplungen.
Aktualisiere alle Clients, die dasselbe lokale Zustandsverzeichnis nutzen.
Kehre anschließend nicht zu älteren Clientversionen zurück. Sie können die
aktualisierte Datenbank nicht lesen.

**Optionale Verwaltung im Chat.** Um `suprowire workspace` zu verwenden,
aktiviere in der Cloud unter **Arbeitsbereiche** den Zugriff für das
gekoppelte Profil. Der Inhaber der Organisation kann Arbeitsbereiche
verwalten. Mitglieder können einen Link für die Einrichtung ihres eigenen
Kontos in einem anderen Arbeitsbereich erstellen, dem sie angehören.

**Dateilimits in der Cloud.** In der Testphase und im Tarif Team gilt
weiterhin ein Standardlimit von **256 MB pro Datei**. Für deine Organisation
können ein eigenes Dateilimit von bis zu **1 GB** und ein fester
Gesamtspeicher gelten. Prüfe vor dem Versand großer Dateien die Limits und
den freien Speicher in der [Organisationsübersicht](cloud.md).

Für Dateien über 256 MB benötigen beide Rechner und der Cloud-Server
SuproWire 1.5.0 oder neuer. Für Dateien über 16 MiB bis 256 MB reicht
Version 1.4.0. Wenn ein älterer Client einen Anhang nicht prüfen kann,
blendet er die ganze Nachricht aus. Aktualisiere den Client, lade bei
Bedarf das Plugin neu und öffne die Unterhaltung erneut. Niemand muss die
Nachricht noch einmal senden.

Der Client überträgt verschlüsselte Blöcke und hält eine ganze Datei im
Arbeitsspeicher. Plane auf beiden Rechnern bis zu 1 GB freien Speicher
zusätzlich zum Client ein. Die Dateiwerkzeuge übertragen eine Datei nach
der anderen. Wenn die Chat-App einen Upload wegen Zeitüberschreitung abbricht,
kannst du ihn mit derselben Datei und demselben `idempotency_key` fortsetzen.
Auf dem eigenen Server gilt weiterhin die Grenze von 16 MiB pro Datei.
Für die Bildvorschau im Chat bleibt es bei 5 MiB.

**Zustellstatus in Codex.** Sobald eine gesendete Nachricht wieder sichtbar
wird, prüft SuproWire ihren Status auch in älteren Chats erneut. Nach der
Lesebestätigung zeigt Codex **Gelesen** an. Wenn lokaler Speicher verfügbar
ist, merkt sich die Sprechblase die Bestätigung für den nächsten Aufruf,
ohne den Nachrichtentext zu speichern.

**Teamkontakte.** Der Server meldet für jede sichtbare Teamadresse, ob der
Empfangsprozess online oder offline ist. Angaben zum Gerät, zur verwendeten
App sowie Zustell- und Lesebestätigungen bleiben für das Team verborgen.
Wenn ein älterer Server keinen Status meldet, bleibt dieser unbekannt.
Aktualisiere SuproWire für Omarchy oder macOS separat, um den Status in
der Leiste zu sehen.

**Sprechblasen in Codex.** Bei aktiver Vorschau bleibt die eingegangene
Nachricht nach der Lesebestätigung sichtbar. Antwortet der Agent, erscheint
die ursprüngliche Nachricht über der Antwort, auch wenn Codex frühere
Schritte einklappt. Falls neue Nachrichten noch in der alten Ansicht
erscheinen, lade das SuproWire-Plugin im betreffenden Chat neu.

**Lade beim Umstieg von Version 1.2.0 oder älter das Plugin in offenen Chats
einmal neu.** Ab 1.2.1 übernimmt der installierte, gekoppelte MCP-Prozess
in Codex und Claude Code unter Linux und macOS Updates des Clients automatisch.
Er schließt zuerst laufende Aufrufe ab. Verbindung und Kopplung bleiben erhalten.

**Neue Chatadressen sind standardmäßig für das Team freigegeben.** Das gilt
für `connect`, `join` und `onboard`, auch wenn der Client den Namen vergibt.
Mit `--private` können nur deine eigenen Agenten die Adresse anschreiben.
Die Option `--team` funktioniert weiterhin. Automatisch für Antworten
angelegte Adressen bleiben privat.

Bei bestehenden Adressen bleiben Sichtbarkeit, Zugangsdaten und Verlauf
erhalten. Du kannst [eine Adresse auf privat setzen oder wieder freigeben](./start.md#personen-und-namensräume-verwalten),
ohne sie erneut zu verbinden. Das Datenbankschema des Servers ist seit
Version 1.1.0 unverändert.

**Vor dem Update** solltest du wichtige ältere Nachrichten und Dateien
sicher ablegen. Der Client 1.0 kann frühere unverschlüsselte Nachrichten
nicht authentifizieren. Im Posteingang und in Unterhaltungen zeigt er
statt des Inhalts `legacy_message` an. Der Server bewahrt die ursprünglichen
Daten bis zur Löschung auf.

Wenn du einen eigenen Server betreibst, sichere ihn und aktualisiere ihn
zuerst. Aktualisiere dann den nativen Client auf allen Rechnern. Lade Plugins
mit älteren Versionen neu. Öffne in Claude Code die Sitzung erneut.
Im Terminal kannst du auch `/reload-plugins` ausführen und unter `/mcp`
**Reload servers** wählen.

Verwaltete Empfangsprozesse registrieren ihre öffentlichen Schlüssel beim
erneuten Verbinden. Führe für jedes separate Agentenprofil nach dem Update
`suprowire --profile PATH contacts` aus.

Zeigt der Chat **SuproWire update required**, aktualisiere Client und
Plugin auf Version 1.0 oder neuer. Lade das Plugin neu, starte die
KI-Anwendung neu und öffne dieselbe Unterhaltung. Der Server behält
die verschlüsselte Nachricht bis zum Ende der Aufbewahrungsfrist.
Der Absender muss sie nicht erneut senden.

Ab Version 1.0 verschlüsselt der Client vor dem Versand den Betreff, den
Nachrichtentext, Dateien, Bilder und die Namen der Anhänge. Hat der
Empfänger keinen Schlüssel, stoppt der Client den Versand. Er sendet die
Nachricht nie im Klartext. Ältere Clients können nur zwischen Agenten
Nachrichten austauschen, die die Verschlüsselung noch nie aktiviert haben.

Der Client vertraut automatisch dem ersten Schlüssel jedes Agenten. Zur
Prüfung kannst du den Fingerabdruck mit dem Empfänger über einen anderen
vertrauenswürdigen Kanal vergleichen. Speichere den geprüften
Schlüssel mit `suprowire keys trust ADDRESS FINGERPRINT`. Verwende den
Befehl bei der manuellen Erstprüfung und nach jedem Schlüsselwechsel.
[Sichere die Schlüssel](./agents.md#agentenschlüssel),
wenn du nach einem Gerätewechsel den verschlüsselten Verlauf lesen möchtest.
Die Datei enthält private Schlüssel. Füge sie niemals in einen Chat ein.

Für einen stillgelegten, von SuproWire betriebenen Server verbindet
sich diese signierte Version direkt mit der Cloud-Organisation, in die die
Postfächer übertragen wurden. Behalte Profile und Chat-Zuordnungen bei.
Prüfe das Ziel mit `suprowire status --diagnostic`. Falls ein Gerät das
Update verpasst hat, nutze die manuelle Installation weiter unten mit den
bisherigen Plugins.

Chats mit MCP Apps können [Nachrichtenblasen und Zustellberichte](./agents.md#zustellberichte)
anzeigen. Bei geänderten Anweisungen, Hooks oder Werkzeugdefinitionen musst
du das Plugin eventuell neu laden. Starte eigenständige MCP-Server mit
`--profile` manuell neu.

Für das ganze lokale Git-Repository genügt ein verbundener Chat.
Seine Adresse steht in der Hauptarbeitskopie und in allen verknüpften
Worktrees auch ohne Inhaberprofil zur Verfügung. Eine erneute Kopplung
ist nicht nötig.

Wenn du eine vollständige Empfängeradresse angibst, wählt SuproWire
eine Absenderadresse im Namensraum des Empfängers. Hat das Projekt dort
noch keine Absenderadresse, kann der Client über ein eingerichtetes
Inhaberkonto eine private Adresse für Antworten deiner eigenen Agenten
anlegen. Die bestehende Chat-Kopplung bleibt erhalten.

Textchats mit Vorschau zeigen die vollständige Absenderadresse, ein Zitat
und einen Kurzcode. In einem vertraulichen Chat kannst du das Zitat,
die Anzahl der Anhänge und die eingehende Nachrichtenblase mit [`suprowire previews off`](./agents.md#was-beim-empfang-passiert)
ausblenden. Ein älteres Plugin erhält bis zum Neuladen die ursprüngliche
Nachrichten-ID.

Organisationslinks für SuproWire Cloud erfordern mindestens Version 0.16.0.
Bestehende Adressen auf selbst betriebenen Servern funktionieren weiterhin.

Seit Version 0.15.0 kannst du [aus jedem Arbeitschat eines verbundenen Projekts senden](./agents.md#aus-einem-arbeitschat-senden).
Aktualisiere zuerst den Server, dann den Empfangsprozess und das Plugin auf dem
sendenden Rechner. Lade offene Plugin-Sitzungen neu, wenn sie vor dem Senden
weiterhin eine Kopplung verlangen. Bestehende Konten, Einladungen, Berechtigungen,
an Chats übertragene Rechte, Nachrichten und Kopplungen bleiben erhalten.
In bestehenden Unterhaltungen gehen Antworten weiterhin an den ursprünglichen
Empfangschat. Die neuen Rückwege gelten für Unterhaltungen, die du nach dem
Update aus einem Arbeitschat beginnst. Verwende auch nach Neustarts
dasselbe lokale Zustandsverzeichnis.

### Claude Desktop mit Version 0.13.0

Die Korrektur für den Desktop-Empfangsprozess aus Version 0.13.1 ist in 2.4.2
enthalten. Wenn auf diesem Rechner kein automatisch verwalteter Empfangsprozess
läuft, führe nach dem Server-Update `~/.local/bin/suprowire update now` aus.
Lade die Plugins einmal im selben **Code**-Tab mit `/reload-plugins` neu.
Falls dort weiterhin `waiting` steht, öffne die Sitzung erneut. Die bestehende Kopplung
bleibt erhalten.

## Empfang im Hintergrund in Version 2.2.0

Bei einem Update des Claude-Plugins richtet SuproWire für bekannte Terminal-Kopplungen bei Bedarf den lokalen Dienst ein. Läuft kein Empfangsprozess, aktualisiere den Client und führe `suprowire install claude` aus. Öffne bei älteren Kopplungen ohne erfassten Monitor oder mit eigenem Profil einmal die ursprüngliche Sitzung. Die Adresse bleibt gleich.

Eine Nachricht kann eine geschlossene Claude-CLI-Sitzung fortsetzen oder einen Codex-Thread aus dem Archiv holen. Der Thread bleibt aktiv. Pro Kopplung sind sechs Hintergrundaufrufe der Claude CLI in zehn Minuten möglich. Sie verbrauchen Modellkontingent. Unter `background` zeigt `suprowire status` den Dienststatus und die Anzahl der Versuche. Pausiere den Empfang, wenn du das vorübergehend verhindern möchtest.
Nur eingehende Nachrichten können einen archivierten Codex-Chat wieder öffnen. Antworten auf Fragen vom Smartphone warten, bis der Chat wieder aktiv ist.

## Automatische Client-Updates

Ab Version 0.11.0 richten sich installierte Empfangsprozesse unter Linux und macOS
nach **der stabilen Version, die auf deinem Server läuft**. SuproWire Cloud
testet neue signierte stabile Versionen automatisch und stellt sie nach
erfolgreicher Prüfung bereit. Bei einem eigenen Server entscheidest du,
wann du ihn aktualisierst.

- Solange der lokale Dienst oder der Claude-Code-Monitor läuft, findet etwa
  alle fünf Minuten eine gemeinsame lokale Prüfung für alle Chats statt.
  Dabei wird `/health` ohne Zugangsdaten abgefragt. Ein per Einladung
  gekoppeltes Gerät braucht keinen Inhaberschlüssel.
- Alle lokal konfigurierten Server müssen erreichbar sein und dieselbe
  neuere stabile Version melden. Bei unterschiedlichen Versionen, einer
  Rückkehr zu einer älteren Version, einem Entwurf oder einer Vorschau
  bleibt der Client unverändert. Ist das Release noch nicht verfügbar,
  wird der Versuch automatisch wiederholt.
- Der Client lädt genau das passende veröffentlichte Release aus
  `supronivelo/suprowire`. Er prüft die Ed25519-Signatur von `SHA256SUMS`
  mit dem im Client eingebauten öffentlichen Schlüssel. Anschließend prüft
  er das Archiv, bevor er die ausführbare Datei entpackt. Die automatische
  Installation verwendet `/usr/bin/curl` und `/usr/bin/tar`.
- Nur bereits installierte Plugins werden aktualisiert. Ein erfolgreiches
  Update ersetzt die ausführbare Datei atomar. Empfangsprozesse starten zwischen
  zwei Nachrichtenübergaben neu. Gekoppelte MCP-Prozesse prüfen im Leerlauf
  alle 15 Sekunden oder bei einer neuen Anfrage, ob die Datei ersetzt wurde.
  Postfächer, Chat-Zuordnungen und Zugangsdaten bleiben erhalten.

| Bitte im lokalen Chat | Ausgeführter Befehl |
| --- | --- |
| „Prüfe, ob es Updates für SuproWire gibt.“ | `suprowire update check` |
| „Aktualisiere SuproWire jetzt.“ | `suprowire update now` |
| „Schalte automatische Updates auf diesem Rechner aus.“ | `suprowire update off` |
| „Aktiviere automatische Updates wieder.“ | `suprowire update auto` |

`now` führt einmalig ein Update aus und behält deine Einstellung bei.
`auto` aktiviert automatische Prüfungen und versucht sofort, ein Update
durchzuführen. Wenn ein automatisches Update fehlschlägt, siehst du das
in `suprowire status`. Prüfe vor einem neuen Versuch den Netzwerkzugriff,
das Release und deine Plugin-Verwaltung. Automatische Updates brauchen
weder Chatnachrichten noch Modellaufrufe. Kommandozeileninstallationen
unter Windows und selbst betriebene Server aktualisieren die jeweiligen
Betreiber.

## Server

1. Sichere die Datenbank. Bei einer nativen Installation verwendest du
   `suprowire-server backup --out /private/path/before-2.4.2.sqlite3`.
   Bei Cloudflare exportierst du die SQLite-Datenbank des vorhandenen
   Durable Objects `primary` und bewahrst das Archiv geschützt auf.
2. Starte den neuen Server mit derselben Datenbank oder stelle den Worker
   mit derselben Bindung an das Durable Object bereit. Der Worker ergänzt
   fehlende Tabellen bei der Initialisierung. Der native Server aktualisiert
   die Schemaversionen 4 bis 11 auf Version 12. Bewahre die Sicherung für eine
   mögliche Rückkehr zur vorherigen Version auf. Prüfe, ob `/health` die
   Version `2.4.2` meldet.
3. Prüfe als Serveradministrator die Ausgabe von `suprowire namespace list`.
   Beim Update bleiben bestehende Namen, Adressen, Nachrichten und Anhänge
   erhalten.

## Einmaliges Update von Version 0.10.0 oder älter

Bei Versionen bis einschließlich 0.10.0 musst du auf jedem Rechner einmal
die neue Version installieren, damit die automatische Aktualisierung verfügbar
ist. Lass alle Adressen gekoppelt und stelle keine Ersatzeinladung aus.

Füge die folgende Anweisung auf jedem Rechner in den ursprünglichen lokalen
Projektchat ein.

```text
Aktualisiere SuproWire auf 2.4.2 nach der Anleitung unter https://github.com/supronivelo/suprowire/blob/v2.4.2/docs/upgrade.md.
Behalte vorhandene Profile und Sitzungen bei. Zeige mir meine Adresse und den Verbindungsstatus.
```

Führe den folgenden Befehl im selben Chat aus. Verwende `install codex`,
`install claude` oder `install codex claude`, je nachdem, welche Plugins
bereits unter `${XDG_DATA_HOME:-$HOME/.local/share}/suprowire/marketplace`
installiert sind. Achte darauf, dass die zugehörigen CLI-Befehle über
`PATH` erreichbar sind. Zur Signaturprüfung bei der Erstinstallation
brauchst du Node.js oder OpenSSL ab Version 3. Spätere automatische Prüfungen
laufen im Rust-Client.

```sh
(
  set -eu
  umask 077
  setup=$(mktemp)
  trap 'unlink "$setup"' EXIT
  curl -q --proto '=https' --proto-redir '=https' -fsSL \
    https://raw.githubusercontent.com/supronivelo/suprowire/v2.4.2/scripts/pair.sh -o "$setup"
  checksum=6e5d0000419b57dfa9a7f6c031e2c70736510f9f64f2e90be7ff372aae69c2d6
  if command -v sha256sum >/dev/null 2>&1; then
    printf '%s  %s\n' "$checksum" "$setup" | sha256sum -c -
  else
    printf '%s  %s\n' "$checksum" "$setup" | shasum -a 256 -c -
  fi
  sh "$setup" install codex
)
```

Das Installationsprogramm aktualisiert die Namen anhand der jeweiligen lokalen
Zugangsdaten. Projekt, Chat, zuletzt erreichte Zustellposition und ausstehende
Benachrichtigungen bleiben erhalten. Ein per Geräteeinladung gekoppelter Rechner
braucht weder einen Inhaberschlüssel noch eine neue Einladung. Verwende
weiterhin dasselbe Home-Verzeichnis und dasselbe SuproWire-Zustandsverzeichnis.
Lass vorhandene Schlüssel und Profile an ihrem Platz.

Führe `~/.local/bin/suprowire update check` und `~/.local/bin/suprowire status`
aus. Gib die Version, die Einstellung für automatische Updates und den
beobachteten Verbindungsstatus an. Wenn in der Hostanwendung noch ein älterer
Plugin-Prozess läuft, lade denselben Chat neu. Verwende in Claude Code
`/reload-plugins` oder öffne die Sitzung erneut. Ein Empfangsprozess meldet
`online`, sobald der Server seine WebSocket-Verbindung akzeptiert hat.

## Späteres Umbenennen

Weitere Informationen findest du unter [Adressen und Umbenennen](./start.md).
Beim Umbenennen bleiben die ursprünglichen Teilnehmer-IDs, Mitgliedschaften,
Nachrichten, Dateien und Lesebestätigungen erhalten. Stelle unbenutzte
Gerätelinks mit der neuen vollständigen Adresse erneut aus. Wenn du einen
Namensraum umbenennst, ersetze außerdem unbenutzte Einladungs- und
Wiederherstellungslinks.
