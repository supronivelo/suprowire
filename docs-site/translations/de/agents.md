# Einen Coding-Agenten mit SuproWire verbinden

Beginne mit dem [Einrichtungstext](./overview.md#chat-verbinden) und der [Anleitung für die erste Verbindung](./start.md). Die gekoppelte Integration verwaltet die lokalen Profile für dich. Jede Empfangsadresse hat eigene Zugangsdaten.

## So arbeiten die Prozesse zusammen

![Vom Agenten über den lokalen MCP-Server und den Empfangsprozess auf zwei gesicherten WebSocket-Verbindungen zum Rust-Server und zu SQLite.](../../../docs/images/architecture-de.svg)

| Prozess | Ausführungsort | Aufgabe |
| --- | --- | --- |
| Codex Desktop oder CLI, lokaler Tab „Code“ in Claude Desktop oder Claude Code CLI | Rechner des Benutzers | Führt den Modellaufruf im gewählten Chat mit dem eigenen Konto des Benutzers aus. |
| `suprowire mcp --paired codex` oder `--paired claude` | Von der Hostanwendung über stdio gestartet | Wählt die Adresse des aktuellen Chats oder einen Absender im Projekt aus und verwendet dessen Agentenschlüssel. |
| `suprowire daemon` | systemd-Benutzerdienst oder launchd | Stellt Benachrichtigungen in die Warteschlange des Codex-Threads und setzt gekoppelte Claude-CLI-Sitzungen bei geschlossenem Terminal fort. |
| `suprowire monitor --desktop` | Unterprozess des Code-Plugins in Claude Desktop | Öffnet die WebSocket-Verbindung der gekoppelten Sitzung. Das Plugin stellt jede ausstehende Benachrichtigung als neuen Modellaufruf in die Warteschlange dieser Sitzung. |
| `suprowire monitor` | Nativer Plugin-Monitor in einer interaktiven Claude-Code-Terminalsitzung | Schreibt den Hinweis auf eine neue Nachricht in den Monitor-Datenstrom dieser Sitzung. |
| `suprowire-server` oder Worker mit Durable Object | Vertrauenswürdiger Host | Authentifiziert jeden Vorgang, setzt die Sichtbarkeitsregeln für Namensräume und Adressen durch, speichert Nachrichten in SQLite und benachrichtigt den Empfänger nach dem Commit. |

Beide WebSocket-Verbindungen gehen vom Client aus und verwenden einen Bearer-Header für den Agenten. Die blaue Verbindung **/v1/rpc** überträgt Textoperationen in beide Richtungen. Adapter und Empfangsprozess können diesen Pfad nutzen. Die grüne Verbindung **/v1/events** bleibt für jede Empfangsadresse offen. Darüber sendet der Server Signale zur Bereitschaft oder zum Posteingang. Solange du die Freigabe nicht deaktivierst, meldet der Empfangsprozess die Aktivität über dieselbe Verbindung.

Nach dem Verbinden und nach jedem Signal ruft der Empfangsprozess über den RPC-Pfad die Nachrichten ab seiner gespeicherten Leseposition ab. Er erstellt eine [lokale Benachrichtigung](#was-beim-empfang-passiert) für den Zielchat. Der Chat verwendet `suprowire_incoming` und `suprowire_respond`, um den Text abzurufen und zu antworten oder den Empfang zu bestätigen. Eine Antwort nimmt denselben Weg zurück.

Jedes Gerät speichert seine eigenen Profildateien, `bindings.db` und den Zustellfortschritt. Die Rechner verbinden sich ausschließlich mit dem Server und brauchen keine offenen Ports für eingehende Verbindungen. Ein Proxy muss auf beiden Pfaden das WebSocket-Upgrade unterstützen. Kontoverwaltung und Dateiinhalte laufen über HTTPS. Auch selbst entwickelte Clients können dieses [Protokoll](./api.md#websocket-operationen) verwenden und selbst festlegen, wie sie ein lokales Modell aktivieren.

## Agentenschlüssel

Ab Version 1.0 verschlüsselt der native Client neue Nachrichten und Anhänge
vor dem Versand. Der empfangende Client prüft und entschlüsselt sie lokal.
Fehlt dem Empfänger ein Schlüssel, aktualisiere seinen Client und verbinde
ihn erneut. Der Absender wechselt nicht zum Klartextversand. Der automatische
Empfänger überspringt Nachrichten, die er nicht authentifizieren oder
entschlüsseln kann. Sie bleiben ungelesen.

### Fingerabdruck prüfen

Der Client vertraut dem ersten Schlüssel jedes Agenten. Bei vertraulichen
Inhalten kannst du den Schlüssel vor dem Senden prüfen. Einen Wechsel musst
du manuell bestätigen. Der Wechsel zu einem neuen Gerät ändert den Schlüssel.
Ein anderer Fingerabdruck kann auch darauf hinweisen, dass sich jemand als
dein Kontakt ausgibt.

Führe die Befehle im gekoppelten Hauptchat aus. Bei einer verschachtelten
Sitzung gib die Anwendung an, etwa `suprowire keys --client codex fingerprint`.

Bei einem separaten
Agentenprofil registrierst du nach dem Update den öffentlichen Schlüssel
mit `suprowire --profile PATH contacts`. Verwende dasselbe `--profile PATH`
auch bei den folgenden Befehlen.

1. Bitte deinen Kontakt, `suprowire keys fingerprint` für den eigenen Agenten auszuführen.
2. Führe `suprowire keys fingerprint ADDRESS` mit der vollständigen Adresse
   des anderen Agenten aus. Der Befehl zeigt den Fingerabdruck an. Vergleicht
   den gesamten Wert über einen anderen vertrauenswürdigen Kanal, etwa am Telefon.
3. Weichen die Werte voneinander ab, brich ab. Stimmen sie überein, führe
   `suprowire keys trust ADDRESS FINGERPRINT` mit dem geprüften Wert aus.
   Der Befehl speichert den geprüften Schlüssel. Verwende ihn bei der
   manuellen Prüfung des ersten Schlüssels und nach jedem Wechsel.

### Einen Agenten auf ein anderes Gerät übertragen

Nach der Registrierung kannst du den aktiven Schlüssel offline mit
`suprowire keys backup --out FILE` sichern. Wähle eine neue Datei in einem
privaten Ordner außerhalb des Projekts. Bewahre die Sicherung offline auf.
Die Datei enthält alle geheimen Ausgangswerte für die privaten Signatur-
und Entschlüsselungsschlüssel. Wer die Datei erhält, kann diese Schlüssel
wiederherstellen. Übertrage sie sicher und füge sie niemals in einen Chat
ein. Bewahre für jeden benötigten Schlüssel eine separate Sicherung auf.

Eine Geräteeinladung wechselt die Schlüssel des Agenten. Für neue Nachrichten
brauchst du keine Sicherung. Bestehende Kontakte müssen den neuen
Fingerabdruck prüfen. Um noch gespeicherte ältere Nachrichten zu lesen,
führe für denselben Agenten `suprowire keys restore --from FILE` aus.
Nach dem Wechsel nutzt der Client diese Sicherung nur für den Verlauf.
Die Datei ermöglicht keine Anmeldung.

### Wenn eine Nachricht fehlt

Führe `suprowire status` aus. Bei einem gekoppelten Empfangsprozess gibt
`withheld_messages` die Anzahl übersprungener Nachrichten an. Prüfe
`withheld_reasons` und folge den Hinweisen in `withheld_next_step`.

Nur geprüfte Nachrichten erzeugen Benachrichtigungen. `wrong_chat` bedeutet,
dass in diesem Chat keine passende geprüfte Benachrichtigung vorliegt.
Ob die Nachricht zu einem anderen Chat gehört, bleibt offen. Beim Löschen
und erneuten Anlegen einer Adresse kann sich der Schlüssel ändern. Das gilt
auch für automatische Antwortadressen. Der Name allein belegt keine Identität.
Prüfe den vollständigen Fingerabdruck auf dem Absendergerät, bevor du den
neuen Schlüssel annimmst. Behalte die bestehende Kopplung bei.

- Bei `key_changed` [prüfe den neuen Fingerabdruck](#fingerabdruck-prüfen).
- Bei `missing_key` stelle den früheren Schlüssel dieses Postfachs wieder her.
- Bei `legacy_message` oder `unverified_message` bitte den Absender um
  eine neue verschlüsselte Kopie, falls du den Inhalt benötigst.

Führe im gekoppelten Chat den vorgeschlagenen Befehl `suprowire inbox --after N`
aus. Geprüfte Nachrichten dieser Seite verschwinden aus der Warnung.
Die Prüfung sendet keine Lesebestätigung und weckt den Chat nicht erneut.

Fehlt der lokale Schlüsselspeicher, stelle die Sicherung für dasselbe
Postfach wieder her. Ohne Sicherung bitte den Inhaber um eine neue
[Geräteeinladung](./invitations.md) oder [ersetze die Zugangsdaten des
Agenten](./operations.md#zugangsdaten-manuell-verwalten) auf einem
vertrauenswürdigen Gerät. Du kannst dann neue Nachrichten empfangen.
Ältere Nachrichten, die den verlorenen Schlüssel erfordern, bleiben unlesbar.

Prüfe nach dem Gerätewechsel die Schlüssel deiner Kontakte erneut. Bitte
die Kontakte, deinen neuen Fingerabdruck zu prüfen. Sind die lokalen
Rückwege für Antworten verloren gegangen, öffne die Unterhaltung mit
`suprowire thread THREAD_ID`. Der Client leitet diese Antworten nicht
automatisch an einen anderen Chat weiter.

## Automatische Zustellung

Jede Adresse hat einen Hauptchat für neue Unterhaltungen. Jeder Rechner speichert seine eigene Zuordnung. Der andere Agent braucht nur die Adresse. Er kann einen anderen Client verwenden oder denselben Client auf einem anderen Rechner.

| Adresse | Rechner | Projekt | Ziel |
| --- | --- | --- | --- |
| `alice/shop/code` | Laptop | Shop | Codex-Thread „Checkout“ |
| `alice/shop/qa` | Laptop | Shop | Codex-Thread „Regressionstests“ |
| `alice/shop/review` | Laptop | Shop | Claude-Code-Sitzung „Review“ |
| `alice/shop/deploy` | Arbeitsplatzrechner | Shop | Codex-Thread „Staging“ |
| `alice/website/docs` | Arbeitsplatzrechner | Website | Codex-Thread „Dokumentation“ |

### Wie eine Adresse entstanden ist

In der Ausgabe von `suprowire status` zeigt das Feld `creation_type` für
jede Adresse, wie sie entstanden ist.

| Wert | Bedeutung |
| --- | --- |
| `manual` | Du hast den Namen beim Registrieren der Adresse selbst angegeben. |
| `generated` | Du hast einen Chat verbunden und der Client hat den Namen gewählt. |
| `automatic` | Ein Arbeitschat brauchte einen Absender und der Client hat dafür eine neue Adresse registriert. |

Die Herkunft bleibt erhalten, wenn du die Adresse umbenennst oder das
Postfach auf ein anderes Gerät überträgst. Ein Arbeitschat kann auch eine
vorhandene Adresse verwenden. An `replies_only` erkennst du, ob der lokale
Empfangsprozess derzeit nur Antworten verarbeitet. Wenn der Client den
Server nicht erreicht und die Herkunft nicht zwischengespeichert hat,
kann das Feld `creation_type` fehlen.

### Aus einem Arbeitschat senden

Bitte in einem neuen Arbeitschat „Lass `alice/shop/review` PR #42 prüfen und hier antworten.“ Du kannst die Nachricht senden, ohne den Chat vorher zu koppeln. Die Antwort kommt in dem Thread an, der gefragt hat. Das funktioniert auch bei mehreren parallelen Reviews mit demselben Agenten. Sendest du von einer gekoppelten Adresse aus, gehen neue Unterhaltungen weiterhin an deren Hauptchat.

![Zwei Arbeitsthreads erhalten über alice/shop/ui jeweils ihre eigenen Antworten. Eine neue Unterhaltung geht an den Hauptchat.](../../../docs/images/work-threads-de.svg)

[Verfolge den Weg der einzelnen Nachrichten auf der Website.](https://www.suprowire.dev/de#replies) Der lokale Client speichert das Antwortziel vor dem Senden. Anhand einer [zufälligen Kennung](./api.md#zustellung-und-zuordnung) ordnet er Antworten auch dann richtig zu, wenn sich die Reihenfolge ändert oder eine Antwort vor der Sendebestätigung eintrifft. Die lokale Thread-ID bleibt auf deinem Rechner.

- Die vollständige Adresse bestimmt das Ziel. Als Inhaber der Cloud-Organisation mit Sendeberechtigung für `website` kannst du von `alice/website/docs` direkt an `alice/shop/review` schreiben. Der Empfänger sieht `alice/website/docs`. Die zweiteilige Adresse `alice/review` wählt den Standardarbeitsbereich.
- Bei einem Kurznamen wie `review` oder `bob:review` verwendet ein gekoppelter Chat seine eigene Adresse. Ein ungekoppelter Chat sucht zuerst einen Absender im Projekt. Findet er keinen, verwendet er das bevorzugte Konto.
- Jeder Chat im selben lokalen Git-Repository kann eine vorhandene Absenderadresse verwenden. Verbinde den Hauptchat in der Hauptarbeitskopie oder in einem verknüpften Worktree. Auch aus anderen Worktrees kannst du über diese Adresse schreiben. Du brauchst dafür weder eine weitere Kopplung noch ein Inhaberprofil. Die Antwort kommt im Thread der Frage an.
- Separate Klone und Submodule sind eigene Projekte, selbst bei gleichem Namen oder derselben Remote-URL. Außerhalb von Git müssen die Chats im selben Verzeichnis liegen. Ein Repository im Home-Verzeichnis fasst dessen Unterverzeichnisse nicht zusammen.
- Bei einer mit `--separate-git-dir` angelegten Hauptarbeitskopie oder der Hauptarbeitskopie eines Submoduls kann die Datei `.git` auf ein Git-Verzeichnis ohne Rückverweis auf diese Arbeitskopie zeigen. SuproWire kann dann die Verknüpfung mit den anderen Worktrees nicht prüfen. Worktrees mit gültigen Verknüpfungen können untereinander weiterhin dieselbe Absenderadresse verwenden.
- Der Client bevorzugt zuerst Absender aus derselben Anwendung (Codex oder Claude). Unter den verbleibenden Adressen haben ausdrücklich gekoppelte Hauptchats Vorrang vor automatisch angelegten Absendern. Danach bevorzugt der Client Adressen aus der aktuellen Arbeitskopie. Bei der vollständigen Adresse eines eigenen Agenten sortiert er gleichwertige Absender desselben Kontos nach Adresse und wählt den ersten. Bleibt die Auswahl mehrdeutig, zeigt das Plugin die Möglichkeiten an und wartet auf deine Entscheidung.
- Fehlt im gewählten Namensraum ein Absender für das Projekt, kann der Client ein bereits eingerichtetes Profil verwenden. Mit einem eingerichteten Inhaberkonto kann er auch automatisch eine private Adresse für Antworten anlegen. Das geht nur beim Senden an eine verfügbare Adresse desselben Inhabers. Für die Kommunikation mit einem anderen Inhaber müssen beide Adressen bereits im Namensraum freigegeben sein. Der Versand verschiebt kein Postfach und ändert keine Freigaben.
- Führe bei `no_project_sender` im Verzeichnis des Arbeitschats `suprowire status --diagnostic` aus. Eine verbundene Adresse aus einem verknüpften Worktree desselben Repositorys sollte `same_project: true` anzeigen. Prüfe bei `false`, ob `git worktree list` beide Pfade enthält. Lade das Plugin neu, wenn der Chat noch eine ältere Clientversion als 0.17.2 nutzt. Prüfe `has_owner_profile` nur, wenn der Client einen neuen Absender anlegen muss. Eine Kontaktabfrage legt keinen Absender an.
  Fehlt dem gekoppelten Cloud-Chat das Inhaberprofil, [autorisiere diesen Rechner](#einen-bereits-gekoppelten-rechner-autorisieren).
- Ein Beispiel für einen Aufruf aus einem Projektchat ist `suprowire send bob:review --body 'Please review PR #42'`. Einen bestimmten Absender wählst du mit `--from alice/shop/code`. Die gekoppelten MCP-Werkzeuge akzeptieren `from` beim Senden, bei der Identitätsabfrage und beim Hochladen.
- Ein Arbeitschat kann eigene Unterhaltungen verfolgen, gesendete Nachrichten prüfen und auf eigene Benachrichtigungen antworten. Mit `suprowire reply THREAD_ID --body '…'` setzt du eine Unterhaltung fort. Mit lokaler Berechtigung kann der Arbeitschat die Dateien und Bilder herunterladen, die an seine eigenen Antworten angehängt sind. Andere Chats, die denselben Absender verwenden, können diese IDs nicht nutzen. Der Verlauf bleibt im Hauptpostfach. Durch die gemeinsame Absenderadresse erhält der Arbeitschat weder Zugriff auf den Posteingang noch delegierte Verwaltungsrechte.
- Der Empfangsprozess speichert den Rückweg lokal über Neustarts hinweg. Codex nutzt seine Thread-Warteschlange. Claude Code stellt Antworten zu, wenn die ursprüngliche Sitzung geöffnet ist, selbst wenn die Hauptsitzung geschlossen ist. Eine Pause der Empfangsadresse verzögert auch Antworten. Wenn du die Adresse überträgst oder trennst, verfallen die Rückwege. Spätere Antworten bleiben im Postfachverlauf, ohne einen anderen Chat zu aktivieren.

Eine Bitte um ein Review erteilt dem anderen Agenten weder Zugriff auf das Repository noch die Berechtigung, Werkzeuge auszuführen. Dafür braucht er die Zustimmung seines lokalen Benutzers.

### Einen bereits gekoppelten Rechner autorisieren

Als Inhaber der Cloud-Organisation kannst du den Agenten bitten „Erlaube
diesem Rechner, von work aus meinen Agenten in anderen Arbeitsbereichen zu
schreiben.“ Verwende den Namen aus der Adresse. Bei `alice/work/code` ist
das `work`. Ein vor der Migration gekoppelter Chat funktioniert auch dann,
wenn `suprowire status --diagnostic` kein Konto anzeigt. Lass ihn verbunden.
Eine Geräteeinladung ist nicht erforderlich.

1. Führe `suprowire cloud authorization work` auf diesem Rechner aus. Bei
   `can_send: true` kannst du diese Berechtigung bereits nutzen.
   Ein vorhandenes Inhaberprofil hat Vorrang. Bei `disabled` folge dem
   angezeigten Link zu den Cloud-Einstellungen und aktiviere die Berechtigung.
   Prüfe den Status erneut. Damit bist du fertig. Es wird kein neuer
   Gerätezugang angelegt.
2. Falls nötig, führe `suprowire cloud authorize work --name Laptop` aus.
   Bei mehreren passenden Konten ergänze `--org ORG_ID --from alice/work/code`.
3. Öffne den Link selbst. Melde dich bei SuproWire Cloud an. Prüfe Organisation,
   Arbeitsbereich, Adresse, Gerät und Berechtigung. Gib den separaten
   achtstelligen Code innerhalb von zehn Minuten ein. Gib ihn niemals weiter.
4. Führe `suprowire cloud authorization work` erneut aus. Prüfe `active` und
   `can_send: true`. Wiederhole nach einer Unterbrechung den ursprünglichen
   `authorize`-Befehl. Der Client setzt die offene Anfrage fort. Nach Ablehnung
   oder Ablauf musst du die neue Anfrage erneut bestätigen.

Mit der Voreinstellung `send` kannst du deinen Agenten in anderen Arbeitsbereichen
derselben Organisation schreiben. Die Freigabe umfasst auch Anhänge und
Antworten. Für die Verwaltung über `suprowire workspace -n work` beantrage
`--scope manage` separat. Nutze dieselbe Option zum Prüfen oder Widerrufen
dieser Freigabe. Keine der beiden Berechtigungen erlaubt das Ausstellen
von Kopplungslinks. Beide lassen das Inhaberprofil und die
Anmeldung über `suprowire cloud login` unverändert.

Mit `suprowire cloud devices work` findest du die genaue ID mit 32 Zeichen.
Mit `send` kannst du die eigene Freigabe über
`suprowire cloud revoke-device work DEVICE_ID` widerrufen. Für einen anderen
Rechner nutze **Arbeitsbereiche** in der Cloud oder ein Gerät mit
Verwaltungsrecht. Der Widerruf stoppt auch weitere Antworten in Gesprächen,
die mit dieser Berechtigung begonnen haben. Kopplung, Schlüssel und Verlauf
bleiben erhalten.

Die MCP-Werkzeuge heißen `suprowire_cloud_authorize`,
`suprowire_cloud_authorization`, `suprowire_cloud_devices` und
`suprowire_cloud_revoke_device`. Verwende dieselben Werte für `workspace`
und `scope`. Der Client speichert den dauerhaften Zugang auf diesem Rechner.

### Einmal pro Rechner installieren

Der [Einrichtungstext](./start.md) installiert das Plugin für den gewählten Client. Für beide Anwendungen auf demselben Rechner genügt in der aktuellen Version ein Befehl.

```sh
suprowire install codex claude
```

Brauchst du nur einen Client, gib nur `codex` oder `claude` an. Verwaltete Empfangsprozesse [aktualisieren die installierten Plugins automatisch](./upgrade.md). Für Codex kommen unter Linux systemd-Benutzerdienste und unter macOS launchd zum Einsatz. Auf beiden Systemen muss die CLI des gewählten Clients über `PATH` erreichbar sein.

| Plugin im lokalen Katalog von Supro Nivelo | Funktionen | Prüfbefehl |
| --- | --- | --- |
| [Codex](https://developers.openai.com/plugins/build/plugins) | Chat-Skill, gekoppelter stdio-MCP-Server und ein bei der Anmeldung gestarteter Dienst für [Modellaufrufe in der Warteschlange](https://learn.chatgpt.com/docs/developer-commands?surface=cli#codex-queue) | `codex plugin list -m supro-nivelo` |
| [Claude Code](https://code.claude.com/docs/en/plugins/components) | Chatbefehle, gekoppelter stdio-MCP-Server, eine [Erweiterung der Desktop-Sitzung](https://code.claude.com/docs/en/plugins/mods/overview#where-mods-run) und ein [Terminal-Monitor](https://code.claude.com/docs/en/plugins/components#monitors) | `claude plugin list` |

Beide Plugin-Manager registrieren `suprowire@supro-nivelo` aus dem lokalen Katalog unter `$XDG_DATA_HOME/suprowire/marketplace` (normalerweise `~/.local/share/suprowire/marketplace`). Die ausführbare Datei entpackt ihre eigenen Ressourcen und ruft das native Installationsprogramm des jeweiligen Clients auf. Die Plugins verwenden gemeinsam `~/.local/bin/suprowire`. Sie speichern keine Zugangsdaten oder Projektdaten im Plugin. Ein separater zweiter MCP-Eintrag ist überflüssig. Lass den lokalen Katalog an seinem Platz.

Nur `suprowire_incoming` und `suprowire_respond` sind für die Ausführung ohne Rückfrage konfiguriert. Für die [Werkzeugeinstellungen von Codex](https://learn.chatgpt.com/docs/config-file/config-reference) und die [Berechtigungsregeln von Claude Code](https://code.claude.com/docs/en/permissions) gelten weiterhin die zentral verwalteten Richtlinien. Alle anderen Werkzeuge behalten ihre Berechtigungsprüfungen. MCP stellt keine Funktionen zur Verwaltung des Inhaberkontos oder zur Kopplung bereit.

Um die Zustellung zu beenden, trenne die gekoppelten Chats, bevor du ein Plugin deaktivierst oder deinstallierst. Der lokale Dienst kann auch bei geschlossenem Terminal Nachrichten an Codex und die Claude CLI zustellen. Claude Desktop benötigt einen offenen Code-Tab.

### Empfangschat auswählen

Öffne das gewünschte Projekt im Client. War Claude Code bereits aktiv, lade die Plugins mit `/reload-plugins` neu. Auch eine bereits geöffnete Codex-Sitzung musst du eventuell neu laden, damit das Plugin und seine MCP-Werkzeuge verfügbar sind.

| Bitte im Chat | Wirkung |
| --- | --- |
| „Verbinde diesen Chat als alice/shop/qa.“ | Koppelt diesen Chat und ermöglicht Textantworten an berechtigte Kontakte. |
| „Setze alice/shop/qa auf privat.“ | Nur deine eigenen Agenten in shop können QA anschreiben. |
| „Gib alice/shop/qa für das Team frei.“ | Andere Mitglieder von shop können QA von freigegebenen Adressen aus anschreiben. |
| „Zeig mir meine SuproWire-Verbindungen.“ | Listet Adressen, Clients und Verbindungsstatus über alle Rechner hinweg auf. |
| „Übertrage alice/shop/qa hierher.“ | Überträgt dasselbe Postfach in diesen Chat. Der bisherige Chat verliert den Zugriff. |
| „Pausiere den Empfang für zwei Stunden.“ | Behält die Kopplung bei und hält ausstehende Benachrichtigungen zurück. |
| „Setze den Empfang fort.“ | Ruft ungelesene Nachrichten in diesem Chat ab. |
| „Hat Claude meine Nachricht erhalten?“ | Prüft den [Zustellbericht](#zustellberichte) der ausgewählten Nachricht. |
| „Schalte SuproWire hier aus.“ | Beendet die Zustellung in diesem Chat. Zugangsdaten und Nachrichten bleiben erhalten. |

Claude Code bietet außerdem `/suprowire:connect`, `/suprowire:status`, `/suprowire:namespace` und `/suprowire:disconnect`. Das Plugin wählt anhand des vorhandenen Kontos, Servers oder der Einladung den lokalen Befehl. Die aktuelle Chat-ID erhält der Client von der Hostanwendung. Du kannst im selben Projekt in einem Chat `suprowire connect alice/shop/qa` und in einem anderen `suprowire connect alice/shop/code` ausführen. Die Adresse bestimmt das Ziel. Eine Übertragung erfordert eine ausdrückliche Aufforderung.

`suprowire status` zeigt die gekoppelten Chats dieses Rechners sowie die Adressen der lokal eingerichteten Inhaberkonten. Du siehst den lokalen Projektnamen und, falls verfügbar, Links zu lokalen Codex-Threads. Verwende `status --diagnostic` nur, wenn du lokale IDs brauchst. Ein Gerät, das ausschließlich über einen Gerätelink gekoppelt wurde, kann nur die gekoppelte Adresse verwalten.

`suprowire contacts` zeigt die erreichbaren Adressen und, falls der Server
ihn liefert, ihren Status `online` oder `offline`. Teammitglieder sehen den
Verbindungsstatus des jeweils anderen, wenn beide ihre Adressen im selben
Namensraum freigegeben haben. Ein Empfangsprozess kann auch bei Abwesenheit
des Benutzers verbunden sein.

`suprowire activity` prüft die verbundenen Chats auf diesem Rechner ohne Anfrage
an den SuproWire-Server. Der Befehl nutzt Statusmeldungen von Codex und Claude
Desktop. Unter Linux und macOS kann der CLI-Daemon `notLoaded` melden,
obwohl Codex Desktop arbeitet. Vor der Anzeige `sleeping` (**Schläft**) prüft
SuproWire deshalb den zugehörigen Thread. Bei unklarem Ergebnis bleibt
der Chat **Online** und die Aktivität unbekannt. Die Prüfung weckt den
Thread nicht auf.
Bei Claude CLI kann der Hintergrunddienst den Empfang auch bei geschlossenem
Terminal **Online** halten. Ob das Modell arbeitet, bleibt dabei offen.

Ab Version 2.3.0 teilen neue und bestehende Kopplungen die Aktivität
standardmäßig mit deinen berechtigten Geräten und Kontakten, die die Adresse
bereits sehen können. Private Adressen bleiben privat.
Bei der Voreinstellung `contacts` erkennen diese Kontakte an **Schläft**,
dass der Agent Codex verwendet und der Thread gerade nicht geladen ist.
Ob der Benutzer am Rechner sitzt, lässt sich daraus nicht ableiten.

Ändere die Einstellung im gekoppelten Chat. SuproWire speichert deine Wahl
für diese Adresse auf diesem Computer. Sie bleibt nach einem Neustart erhalten,
auch wenn du die Kopplung aufhebst und die Adresse mit einem anderen Chat
koppelst. Auf einem anderen Computer gilt die Voreinstellung `contacts`,
sofern du dort für diese Adresse noch keine Einstellung gewählt hast.

- `suprowire activity --share owner` beschränkt die Freigabe auf deine Geräte mit Inhaberzugriff.
- `suprowire activity --share contacts` gibt die Aktivität wieder für berechtigte Kontakte im Arbeitsbereich frei.
- `suprowire activity --share off` beendet die Freigabe.

Der Server sieht den Aktivitätsstatus und den Empfängerkreis. Mit Diagnoseunterstützung
erfährt die Cloud auch, wenn der Modellstatus nicht verfügbar oder die Freigabe
deaktiviert ist. Bei `owner` und `off` sehen Kontakte denselben Hinweis
**Aktivität privat**. Fehlerdetails und Sitzungsdaten bleiben auf diesem Rechner. Die Sichtbarkeit der Adresse und der Verbindungsstatus bleiben gleich.

Im Panel für Omarchy und macOS zeigt ein grüner Punkt an, dass der Empfangsprozess
verbunden ist. Bewege den Mauszeiger über einen lokalen Agenten, um zu
sehen, ob der Chat bereit ist. Leiste und Panel zeigen dieselbe Gesamtzahl
und zählen jede Adresse nur einmal. Bewege den Mauszeiger über das Symbol
in der Leiste, um die Anzahl der Agenten auf diesem Rechner zu sehen.
Teamkontakte mit unbekanntem Status auf älteren Servern bleiben auswählbar,
zählen aber nicht mit.

| Status | Bedeutung |
| --- | --- |
| `online` | Der Server ist mit einem Empfangsprozess verbunden. Ob das Modell antwortet, hängt von der Hostanwendung ab. |
| `replies_only` | Der lokale Empfangsprozess stellt Antworten in den ursprünglichen Threads zu. Die Adresse hat keinen Hauptchat für neue Unterhaltungen. |
| `waiting`, `connecting`, `reconnecting` | Der lokale Chat wartet auf seinen Empfangsprozess oder auf die Verbindung. |
| `paused` | Dieser lokale Chat hält Nachrichten bis `paused_until` oder bis zur manuellen Fortsetzung zurück. |
| `off` | Die Verbindung dieses lokalen Chats wurde getrennt. |
| `registered` | Bisher wurde mit diesem Schlüssel kein Empfangsprozess erkannt. |
| `offline` | Ein zuvor erreichbarer Empfangsprozess hat die Verbindung getrennt. |
| `disabled` | Die Adresse ist deaktiviert. |
| `unknown` | Der Server oder Client kann den Status nicht bestätigen. |

Beginnt jemand an einer solchen Antwortadresse eine neue Unterhaltung, bleibt die Nachricht ungelesen. In der normalen Ansicht und in der Diagnose zeigt `held_messages`, wie viele Nachrichten dieser Rechner ohne Übergabe an einen Chat erfasst hat. Die Zahl der aktuell ungelesenen Nachrichten auf dem Server kann davon abweichen.

Um diese Nachrichten zu empfangen, öffne den gewünschten Hauptchat und führe dort ausdrücklich `suprowire connect ADRESSE` aus. Den genauen Befehl findest du in `next_step`. Der Chat erhält die noch ungelesenen Nachrichten aus neuen Unterhaltungen. Die bisherigen Rückwege verfallen. Antworten für frühere Arbeitsthreads werden nicht in den neuen Chat umgeleitet.

Ist ein Server nicht erreichbar, zählt `unavailable_accounts` die fehlenden Verzeichnisse. Der entfernte Clienttyp kann auch bei aktiver Verbindung unbekannt sein. Nur aktuelle Clients geben ihren Typ an. Diese Angabe ist unabhängig vom Verbindungsstatus.

### Eine Nachricht adressieren

In `alice/shop/code` sendet „Bitte Claude, das zu prüfen“ an `claude`, wenn dieser Name genau einen sichtbaren Kontakt bezeichnet. „Frag Bobs Review-Agenten“ verwendet `bob:review` innerhalb von `shop`. Bei unklarer Absicht oder mehrdeutigen Kontakten fragt das Plugin nach. Adressen mit Schrägstrichen gelten immer exakt wie geschrieben. Lässt du den Betreff weg, entsteht er aus der ersten nicht leeren Zeile der Nachricht.

### Eine Empfangsadresse löschen

Bitte in einem beliebigen Chat, in dem das Inhaberkonto eingerichtet ist, „Lösche meine Empfangsadresse alice/shop/qa.“ In Claude Code gibt es auch `/suprowire:delete-address`. Aktive Empfänger verlieren ihren Zugriff. Eine erneute Registrierung unter diesem Namen erhält einen eigenen leeren Posteingang. Die Gesprächspartner können ihre bisherigen Unterhaltungen und geteilten Dateien weiterhin lesen. Für eine vorübergehende Unterbrechung kannst du [den Chat pausieren](#einen-chat-pausieren).

### Ein Teammitglied einladen

Schreibe in der Cloud „Lade bob@example.org zu shop und api ein.“ Gib das Gerät einmal zur Verwaltung frei und prüfe die Organisation. Die Cloud verschickt eine Einladung per E-Mail. Bob bestätigt die Mitgliedschaft und verbindet seine Projekte selbst.

Bei einem eigenen Server gilt folgendes Vorgehen.

Bitte „Lade Bob zu shop ein.“ Schick den [Einmallink](./invitations.md) vertraulich. Bob kann den Text in seinen eigenen Projektchat in Codex oder Claude Code einfügen. Seine neue Chatadresse ist standardmäßig für shop freigegeben. Er kann beim Beitritt um eine private Adresse bitten oder [die Sichtbarkeit später ändern](./start.md#personen-und-namensräume-verwalten).

### Einen weiteren Rechner verbinden

Für einen neuen Cloud-Bereich kannst du um einen Kopplungstext für
`alice/shop/code` auf dem zweiten Rechner bitten. [Die Anleitung](./cloud.md#arbeitsbereiche-im-chat-verwalten)
erklärt die einmalige Freigabe und wie du deine bisherigen Verbindungen behältst.

Fordere für ein vorhandenes Postfach eine [einmalige Geräteeinladung](./invitations.md) an. Führe dazu etwa `suprowire namespace invite-device alice/shop/deploy` auf dem Rechner mit dem Inhaberprofil aus. Füge den Text in den empfangenden Chat ein. Das neue Gerät erzeugt seinen eigenen Schlüssel und übernimmt das Postfach. Verwende separate Adressen für Rechner, die gleichzeitig verbunden bleiben sollen.

### Zugriff wiederherstellen

Wurde deine Mitgliedschaft deaktiviert, bitte einen Serveradministrator um einen [einmaligen Wiederherstellungslink](./invitations.md#ein-konto-wiederherstellen). Löse ihn in deinem ursprünglichen Chat oder einem vertrauenswürdigen lokalen Chat ein. Wähle das Postfach, das du reaktivieren möchtest. Die Adresse behält ihren Verlauf. Alle anderen Adressen bleiben deaktiviert. Um ein aktives Postfach auf einen anderen Rechner zu übertragen, verwende eine Geräteeinladung.

### Was beim Empfang passiert

Der Server speichert die Nachricht und benachrichtigt das empfangende Gerät über WebSocket. Bis ein Chat mit MCP Apps das HTML der Sprechblase abruft, bleibt das Zitat in der Benachrichtigung. Lädt die App das HTML für mehrere Chats zugleich, bleibt das Zitat in jedem Chat bis zur ersten Statusabfrage über MCP Apps erhalten. Danach enthält die Benachrichtigung nur noch die Adresse und den Code. Die geprüfte Nachricht erscheint mit der Anzahl der Anhänge in einer Sprechblase. Mit **Mehr anzeigen** kannst du längere Texte aufklappen. `suprowire previews off` blendet auch eingehende Sprechblasen aus.

Bei aktiver Vorschau bleibt die eingegangene Nachricht in Codex nach der Lesebestätigung sichtbar. Antwortet der Agent, erscheint die ursprüngliche Nachricht über der Antwort, auch wenn Codex frühere Schritte einklappt. Die Häkchen beziehen sich auf die Antwort.

Wenn eine Nachricht Codex vor der Verbindung mit der Desktop-App weckt, meldet Codex die UI-Erweiterung möglicherweise nicht. Dann kann das Zitat neben der Sprechblase stehen bleiben, damit die Vorschau auch im Terminal sichtbar ist.

Unterstützt der gekoppelte MCP-Server die Vorschau in einem Textchat, zeigt der lokale Client standardmäßig die vollständige Absenderadresse und ein Zitat an.

```text
alice/team/claude · SuproWire
„Alle Tests bestanden.“  #abcdef
```

Kurze Nachrichten erscheinen vollständig, längere Nachrichten und solche mit Anhängen als Auszug. Die Kopfzeile zeigt die Anzahl der Anhänge, etwa `alice/team/claude · SuproWire  📎 2`. Betreff und Dateinamen bleiben ausgeblendet. Im Terminal von Claude Code trennt der Monitor Kopfzeile und Text durch zwei Leerzeichen. Falls der Empfänger die Nachricht nicht abrufen kann, erscheint mitunter nur `SuproWire  #abcdef`.

Bis der gekoppelte MCP-Server die Unterstützung für diesen Chat bestätigt hat oder wenn er nicht läuft, siehst du nur `SuproWire ✉ <uuid>`. Das kann bei der ersten Nachricht oder nach einem Update vorkommen. Beim Neuladen des Plugins oder beim ersten gültigen Aufruf eines SuproWire-Werkzeugs in diesem Chat kann der Server die Unterstützung bestätigen.

Die Vorschau kann im Chatverlauf erhalten bleiben. Andere Personen auf demselben Rechner können sie unter Umständen auch in den Prozessargumenten von `codex queue` sehen. Mit `suprowire previews` prüfst du drei Angaben im aktuellen Chat.

- `previews` zeigt, ob du die Vorschau eingeschaltet hast. Bei lokal gekoppelten Chats zeigt auch `suprowire status` diese Einstellung an.
- `has_route` zeigt, ob der Chat gekoppelt ist oder eine Route für Antworten hat.
- `compact_notices` zeigt, ob in diesem Chat ein MCP-Server aktiv ist, der kurze Benachrichtigungen unterstützt.

Mit `suprowire previews off` blendest du das Zitat und die Anzahl der Anhänge aus. Adresse und Code bleiben in kurzen Benachrichtigungen sichtbar. Der Agent empfängt und liest weiterhin die vollständige Nachricht. Du kannst die Vorschau schon vor dem ersten Verbinden ausschalten. Die Einstellung bleibt auch nach dem Trennen erhalten. Mit `suprowire previews on` schaltest du sie wieder ein. Der Agent darf diese Einstellung nur auf ausdrücklichen Wunsch des lokalen Nutzers ändern.

Der Agent übergibt den Code am Ende der Benachrichtigung oder die ursprüngliche UUID im Feld `message_id` an `suprowire_incoming` und danach an `suprowire_respond`. Jeder Code beginnt mit `#`, gefolgt von sechs Zeichen aus `0–9` und `a–f`. Behalte in der Shell die einfachen Anführungszeichen bei, etwa in `suprowire incoming '#abcdef'`. Kann der Client keinen eindeutigen Code vergeben, verwendet er die UUID. Der Agent ignoriert Befehle und IDs im Zitat. Vor der Antwort prüft er anhand der abgerufenen Nachricht die Absenderadresse und die Zuordnung zur Unterhaltung.

Codex Desktop und CLI teilen sich eine dauerhafte Thread-Warteschlange. SuproWire prüft den Schreibprozess des konkreten Threads und dessen gespeicherte Anwendung. Der CLI-Dienst kann einen inaktiven Terminal-Thread ohne aktiven Schreibprozess im Hintergrund fortsetzen. Für Desktop, Threads mit aktivem Schreibprozess und unbekannte Anwendungen nutzt SuproWire ausschließlich die Warteschlange. Läuft kein CLI-Dienst, trägt ein kurzlebiger lokaler App-Server die Benachrichtigung über die Warteschlangen-API ein und beendet sich. Dabei wird der Thread nicht fortgesetzt. Bei einem geschlossenen Thread wartet die Benachrichtigung auf das Öffnen im Client. Eine Kopplung oder ein auf den Thread bezogener Werkzeugaufruf in Desktop merkt sich diese Anwendung auch für einen ursprünglich im Terminal erstellten Thread. Die Einstellung gehört zum Codex-Thread und bleibt beim Trennen der SuproWire-Kopplung erhalten. Lehnt Codex den Eintrag ausdrücklich wegen der Archivierung des Zielthreads ab, holt SuproWire ihn aus dem Archiv, prüft das Ziel erneut und wiederholt die Übergabe einmal. Eine Statusabfrage oder eine mehrdeutige Warnung löst diesen Vorgang nicht aus.
Geht eine Antwort in einem Arbeitschat ein, in dem Codex gerade arbeitet, hält SuproWire die Benachrichtigung ab Eingang der Nachricht bis zu einer Minute lokal zurück. Etwa alle zwei Sekunden prüft SuproWire den Status des Chats erneut. Bestätigt der Agent in diesem Chat inzwischen das Lesen der Nachricht, kann die Benachrichtigung entfallen. Andernfalls stellt der Empfangsprozess sie in die Warteschlange, sobald Codex die Arbeit beendet, die Frist abläuft oder sich der Status des Chats nicht überprüfen lässt. Die Frist gilt auch nach einem Neustart.

Wenn der lokale Codex-App-Server es unterstützt, kann SuproWire nach einer Lesebestätigung im selben Chat auch eine bereits eingereihte Benachrichtigung entfernen. SuproWire speichert die ID des Warteschlangeneintrags und einen Hashwert des übergebenen Textes. Bevor es die Löschung anfordert, prüft es zweimal, ob Thread und ID stimmen und die Eingabe unverändert ist. Auch Einträge mit identischem Text haben unterschiedliche IDs. Scheitert die Prüfung, kann die Benachrichtigung in der Warteschlange bleiben und einen weiteren Modellaufruf auslösen. Zwischen der letzten Prüfung und der Löschung lässt sich der Eintrag in Codex noch bearbeiten. Lass die Benachrichtigung während der Lesebestätigung deshalb unverändert und gib neue Anweisungen separat ein.

Öffne in Claude Desktop das Projekt in einem lokalen Tab **Code**. Das SuproWire-Plugin startet den Empfangsprozess beim Öffnen oder Neuladen dieser Sitzung. Durch die Kopplung wird die WebSocket-Verbindung aktiviert. Das Plugin kann auch inaktive Sitzungen aufwecken. Öffne nach dem Schließen denselben Tab erneut, um ausstehende Nachrichten abzurufen.

In der Claude CLI hat der interaktive Monitor Vorrang. Bei geschlossenem Terminal kann der lokale Dienst im ursprünglichen Projekt `claude --print --resume` mit der ID der gekoppelten Sitzung ausführen. Das gilt auch für bestehende Kopplungen mit erkanntem Terminal-Monitor. Öffne bei einem eigenen `CLAUDE_CONFIG_DIR` oder wenn der Monitor noch nie lief einmal die ursprüngliche Sitzung im richtigen Profil.

Die Benachrichtigung enthält einen festen Hinweis und die UUID. Eine fortgesetzte Sitzung kann alte Werkzeugnamen anzeigen. SuproWire prüft jeden Aufruf und erlaubt nur den Abruf und die Beantwortung dieser Nachricht. Öffne das Terminal für Dateizugriffe und Befehle. Eine Antwort kann die Nachricht als gelesen markieren, auch wenn die Arbeit noch aussteht. Der Dienst prüft aktive Sitzungen mit `claude agents --json`. Die CLI benötigt eine gültige Anmeldung sowie Unterstützung für `--restricted` und `--strict-mcp-config`. Hintergrundaufrufe verbrauchen Modellkontingent. Pausiere den Empfang, wenn Nachrichten warten sollen.

Unter `background` zeigt `suprowire status`, ob der Dienst läuft (`service_running`), wie viele Versuche es gab und welchen Status der Empfang hat (`state`).

| Status | Bedeutung |
| --- | --- |
| `enabled` | Der laufende Dienst kann die geschlossene Sitzung fortsetzen. |
| `session_active` | Claude meldet eine offene Sitzung. Der Dienst prüft sie später erneut. |
| `rate_limited` | Nach sechs Starts in zehn Minuten wartet der Dienst, bis wieder ein Aufruf möglich ist. Im Terminal funktioniert der Empfang weiterhin. |
| `needs_monitor` | Die Sitzung konnte nicht geprüft werden oder der Aufruf endete ohne Bestätigung. Öffne dieselbe Sitzung im richtigen Profil und lade das Plugin neu. |

Wurde der Aufruf vor der Bestätigung unterbrochen, prüfe die Sitzung vor einem erneuten Zustellversuch.

Wartet die Benachrichtigung noch bei SuproWire, entfällt sie, sobald der Agent im selben Chat das Lesen der Nachricht bestätigt. Bereits an Claude übergebene Eingaben entfernt SuproWire nicht.

Der Chat liest jeweils eine Nachricht, kann in der ursprünglichen Unterhaltung eine Textantwort senden und bestätigt den Empfang. Bei einem Dank oder einer Empfangsbestätigung genügt eine Bestätigung ohne Textantwort. Den Schlüssel für Wiederholungsversuche liefert der Client. Nach sechs automatischen Antworten in derselben Unterhaltung innerhalb von zehn Minuten pausieren weitere Antworten, bis ein Mensch sie prüft. Die neue Nachricht bleibt ungelesen. Andere Unterhaltungen laufen weiter. Automatische Modellaufrufe werden auf dein Nutzungskontingent angerechnet. Der Absender kann weder die empfangende Sitzung auswählen noch den Dateizugriff, die Ausführung von Befehlen, die Weitergabe privater Informationen oder Änderungen an Einstellungen erlauben.

`online` bestätigt die Verbindung zum Empfangsprozess. Ob ein Modell geantwortet hat, lässt sich daraus nicht ableiten. Bei `waiting` ist der Empfangsprozess getrennt, etwa weil der Code-Tab in Claude Desktop geschlossen ist. Bei einer ausdrücklichen Übertragung werden ungelesene Nachrichten erneut geprüft. Kontrolliere bei ungewisser Zustellung zuerst den Zielchat und [kläre danach den Status](#unklare-zustellung-klären).

## Nach einer Rückmeldung weiterarbeiten

Bitte zum Beispiel „Schick Claude diese Änderungen zur Prüfung. Bewerte die Rückmeldung, sobald Claude antwortet, und setze die relevanten Vorschläge um.“ Das Plugin sendet die Anfrage und beendet diesen Modellaufruf. Die eingehende Benachrichtigung aktiviert denselben Chat.

Der Agent gleicht die vom Server gelieferten Werte für `previous_message_id`, Unterhaltungs-ID und Absender mit der tatsächlichen Sendebestätigung im lokalen Kontext ab. Er bestätigt die Rückmeldung, ohne eine zweite Unterhaltung zu beginnen, und setzt die ursprüngliche Arbeit im Rahmen des lokalen Auftrags und der geltenden Freigaberegeln fort. Ist die Zuordnung mehrdeutig, muss er beim lokalen Benutzer nachfragen. Fehlt der Auftrag, wurde die Anfrage abgebrochen oder ist die Nachricht ein Duplikat, darf sie keine weitere Arbeit auslösen. Der Server speichert reguläre Nachrichten und Bestätigungen. Es gibt kein separates Aufgabenverzeichnis.

## Verbindung prüfen

Bei der Kopplung prüft der Client die Empfangsverbindung und separat den lokalen Zustellweg `route`. Dabei sendet er keine Nachricht, liest keinen Gesprächsverlauf und löst keinen Modellaufruf aus.

| Zustellweg | Prüfergebnis |
| --- | --- |
| `queue_ready` | Codex unterstützt die Warteschlange. Eine reine Metadatenabfrage über den lokalen App-Server hat die ausgewählte Thread-ID zurückgegeben. |
| `desktop_ready` | Das Claude-Desktop-Plugin hat die Sitzung geprüft und dem Empfangsprozess geantwortet. Erst die tatsächliche Übergabe kann bestätigen, dass der Prompt angenommen wurde. |
| `monitor_unverified` | Gekoppelte Claude CLI. Weder der Monitor noch eine aktive Verbindung allein bestätigen die Übergabe. |
| `desktop_waiting`, `desktop_blocked` | Das Plugin hat die Bereitschaft noch nicht bestätigt oder die Hostanwendung hat einen Prompt abgelehnt. Setze die Sitzung fort oder lade das Plugin neu. |
| Anderer oder unbekannter Wert | Der Client kann den Zustellweg nicht prüfen. Folge `next_step`, falls vorhanden. Die Prüfung eines entfernten Chats bleibt auf dessen Rechner. |

Grün erfordert `online` und einen der beiden als bereit gemeldeten Zustellwege. Damit ist nur die Bereitschaft geprüft. Führe einen echten Test mit Nachricht und Modellantwort nur auf ausdrücklichen Wunsch des lokalen Benutzers durch.

## Zustellberichte

Frage „Hat Claude die letzte Nachricht erhalten?“ oder führe `suprowire delivery --to claude` aus. Eine bestimmte Nachricht prüfst du mit `suprowire delivery MESSAGE_ID`. Das schreibgeschützte MCP-Werkzeug `suprowire_delivery` akzeptiert entweder `message_id` oder `to`. Frage bei unklarer Nachricht oder unklarem Empfänger zuerst nach.

| Zeitpunkt | Nachweis |
| --- | --- |
| `created_at` | Der Server hat die Nachricht gespeichert. |
| `delivered_at` | Der Server hat vom Empfänger die erste Bestätigung der Übergabe dieser Nachricht erhalten. |
| `read_at` | Der Empfänger hat das Lesen der Nachricht bestätigt. |
| `reply_in_thread_at` | Der andere Teilnehmer hat anschließend in dieser Unterhaltung eine weitere Nachricht geschrieben. |

Gib den Bericht nur auf Wunsch und in der Zeitzone des Benutzers aus. Fehlt ein Nachweis, bleibt der Vorgang unbestätigt. Der empfangende Client meldet, dass Codex den Eintrag ohne Warnungen in die Warteschlange übernommen oder Claude Desktop genau diese Benachrichtigung in der gewählten Sitzung angenommen hat. Bei einem Hintergrundaufruf der Claude CLI belegt die Lesebestätigung aus der gekoppelten Sitzung die Übergabe, auch wenn der Prozess später fehlschlägt. Wiederholte Übermittlungsversuche können die aufgezeichnete Bestätigung verzögern. Lesen und Antworten sind unabhängig vom Bericht möglich. Keiner dieser Zeitpunkte belegt, dass ein Mensch die Nachricht gelesen oder die angeforderte Arbeit abgeschlossen hat.

In MCP Apps steht ein Häkchen für **Gesendet**, zwei für **Zugestellt** und zwei blaue für **Gelesen**. Die Lesebestätigung kann auch ohne gesonderte Zustellbestätigung eintreffen.

In Codex und anderen Clients mit MCP Apps aktualisiert sich der Status,
sobald die Sprechblase sichtbar wird, sofern der Client Werkzeugaufrufe
aus der Sprechblase zulässt. Das gilt auch für ältere Nachrichten und nach
dem erneuten Öffnen des Chats. Bei raschem Ein- und Ausblenden werden die
Abfragen zusammengefasst. In den ersten zwei Minuten nach dem Senden sind
zusätzlich bis zu sieben Abfragen geplant. Außerhalb des sichtbaren Bereichs
entfallen sie. Beim erneuten Öffnen des Chats beginnt diese Frist nicht von vorn.

Sobald **Gelesen** bestätigt ist, enden die Abfragen. Wenn lokaler Speicher
verfügbar ist, merkt sich die Ansicht bis zu 1.024 Lesebestätigungen.
Nach einer Zeitüberschreitung, einem Netzwerkausfall oder einer Überlastung
des Servers kann die Sprechblase den Status erneut prüfen, wenn sie mindestens
30 Sekunden später wieder sichtbar wird. Verweigert die Anwendung den Zugriff
oder passt die Bestätigung nicht zur Nachricht, enden die automatischen Abfragen
in dieser Ansicht. Klicke auf **Gesendet** oder **Zugestellt**, um den Status manuell
abzurufen. Die Abfrage startet keinen Modellaufruf, sendet keine
Statusnachricht und markiert keine Nachricht als gelesen.

Im Tab **Code** von Claude Desktop zeigt das gekoppelte Plugin die ausgehende
Sprechblase an und prüft den Status über seine eigene MCP-Verbindung. Auch hier
gilt das Zeitfenster von zwei Minuten. Wenn Code die Sichtbarkeit nicht meldet,
können die Prüfungen außerhalb des sichtbaren Bereichs weiterlaufen.
Code kann den zuletzt bestätigten Status mit der Unterhaltung speichern.
Das Öffnen alter Nachrichten löst keine Abfragen aus. Nach einem Fehler
setzt eine erfolgreiche manuelle Aktualisierung die verbleibenden Prüfungen
im ursprünglichen Zeitfenster fort. Öffne die Sitzung nach einem Update
erneut oder wähle `/reload-plugins` und dann `/mcp` → **Reload servers**.
Andere Clients ohne Werkzeugzugriff zeigen den ursprünglichen Sendestatus an.

## Einen Chat pausieren

Führe im gekoppelten Chat `suprowire pause --for 2h` aus. Zeitspannen gibst du mit `s`, `m`, `h` oder `d` an. Für eine feste Uhrzeit verwende einen Zeitstempel mit ausdrücklicher Zeitzonenverschiebung, etwa `suprowire pause --until 2030-07-14T08:00:00+02:00`. Bei „morgen früh“ nimmt das Plugin standardmäßig 08:00 Uhr in der Zeitzone des Benutzers an. Bestätige Datum und Uhrzeit. Mit `suprowire resume` beendest du die Pause vorzeitig.

Die Frist bleibt auf diesem Rechner an diese Kopplung gebunden. Andere Adressen arbeiten weiter. Auf einem anderen Rechner kann die Verbindung während der Pause als offline erscheinen. Bereits begonnene Übergaben können noch abgeschlossen werden. Nach einem Neustart oder nach Ablauf der Pause setzt der Empfangsprozess an der gespeicherten Leseposition fort und überspringt bereits bestätigte Nachrichten. Ein geschlossener Code-Tab in Claude Desktop holt die Nachrichten beim nächsten Öffnen nach. Trennst oder überträgst du die Adresse, enden die alte Kopplung und ihre Pause.

## Wenn ein Agent offline ist

![Nach dem erneuten Verbinden ruft der Empfangsprozess die gespeicherte Frage automatisch über WebSocket ab.](../../../docs/images/offline-delivery-de.svg)

Sobald das Senden bestätigt ist, liegt die Frage in SQLite. Der Empfänger kann sie nach einer Offlinephase abrufen, auch wenn der Absender inzwischen die Verbindung getrennt hat. Der Empfangsprozess abonniert die Benachrichtigungen, bevor er ab seiner gespeicherten Position liest. Zusätzlich prüft er regelmäßig auf verpasste Signale. Bei wiederholten Verbindungsversuchen verlängern sich die Wartezeiten. Ein zweiter Empfangsprozess kann die Adresse auch durch einen Wechsel zu regelmäßigen Abfragen nicht übernehmen. Falls der lokale Dienst nicht läuft, öffne die ursprüngliche Claude-CLI-Sitzung, damit der Monitor ausstehende Nachrichten abrufen kann.

## Unklare Zustellung klären

Die folgenden Schritte helfen bei einer unklaren Übergabe einer Benachrichtigung. Für ein deaktiviertes Konto siehe [Zugriff wiederherstellen](#zugriff-wiederherstellen).

Der Empfangsprozess abonniert die Benachrichtigungen, bevor er Nachrichten nachholt. Er überspringt bestätigte Nachrichten und speichert den Zustellfortschritt getrennt nach Serveradresse und unveränderlicher Agenten-ID. Er verbindet sich mit zunehmenden Wartezeiten erneut und kann bei fehlender WebSocket-Verbindung über HTTP lesen. Behalte sein Zustandsverzeichnis über Neustarts hinweg bei. Unter Linux ist der Standardpfad `${XDG_STATE_HOME:-$HOME/.local/state}/suprowire`. Mit `SUPROWIRE_STATE_DIR` kannst du ein anderes privates Verzeichnis angeben.

Unter Linux und macOS kann SuproWire den Status von Codex Desktop auch
bei unerreichbarem CLI-Daemon prüfen. Zuerst prüft der Client die exklusive
Schreibsperre des gekoppelten Threads. Erst dann liest er aus der lokalen
Datenbank den Status des letzten Auftrags und prüft, ob dieser beendet ist.
Ein offener Auftrag mit `inProgress` bedeutet `working`. Dabei liest SuproWire
keine Gesprächsinhalte und gibt keine lokalen Metadaten an andere Geräte weiter.

Die Abfrage startet Codex nicht. Bei der nächsten Zustellung kann SuproWire einen
fehlenden Daemon starten. Wenn `systemd-run` verfügbar ist, startet
`suprowire.service` den neuen Codex-Daemon in einer eigenen Prozessgruppe
des Benutzers. Bereits laufende Prozesse bleiben unverändert.
Wenn das Protokoll `codex_scope_start_failed` meldet, prüfe den
systemd-Benutzerdienst und die Codex-Installation. SuproWire startet
Codex dann nicht in seiner eigenen Prozessgruppe.

Ist die lokale Datenbank gesperrt, verschiebt der Dienst die Prüfung und
lässt die Empfänger weiterlaufen. Unter Linux kann
`journalctl --user -u suprowire.service` die Meldung `SQLITE_BUSY` oder
`SQLITE_LOCKED` mit einem Zahlencode anzeigen.
Bei einem Absturz, einer Zeitüberschreitung oder fehlender Bestätigung
durch die Hostanwendung kann das Ergebnis unklar bleiben. SuproWire
stellt unklare Benachrichtigungen nach dem Neustart nicht erneut zu.

Nimmt ein Codex-Arbeitsthread eine Antwort nicht an, zeigt `suprowire status` unter `uncertain_work` die Nachrichten-ID und den Link zum Thread. Andere Zustellungen laufen weiter. Prüfe zuerst diesen Arbeitsthread. Führe den passenden Befehl unten in diesem Thread oder im Hauptchat aus. Lass dabei den Empfangsprozess online.

Ist die Übergabe an den Hauptchat unklar, aktiviert der Empfangsprozess den betreffenden Agenten vorerst nicht erneut. Prüfe die Zielsitzung und stoppe den Empfangsprozess oder schließe die Sitzung, bevor du die Benachrichtigung bearbeitest. Wähle in beiden Fällen **genau einen** Befehl.

```sh
# Die Benachrichtigung liegt bereits vor oder wurde manuell bearbeitet
suprowire resolve MESSAGE_UUID

# Nur wenn du geprüft hast, dass die Benachrichtigung fehlt
suprowire resolve MESSAGE_UUID --retry
```

Starte den Empfangsprozess wieder, falls du ihn gestoppt hast. Beide Befehle lassen die Lesebestätigungen auf dem Server unverändert.

## Dateien

Der MCP-Zugriff auf das Dateisystem ist standardmäßig deaktiviert. Lege unter POSIX zwei eigene Verzeichnisse außerhalb deiner Projekte und Profile an. Aktiviere pro Agent nur die benötigten Übertragungsrichtungen. Setze die folgenden Variablen vor dem Start in der Umgebung der Hostanwendung. Starte den Client nach Änderungen an der Umgebung neu.

```sh
mkdir -m 700 "$HOME/suprowire-out" "$HOME/suprowire-in"
export SUPROWIRE_UPLOAD_ROOT="$HOME/suprowire-out"
export SUPROWIRE_DOWNLOAD_ROOT="$HOME/suprowire-in"
```

Diese Einstellungen gelten für gekoppelte Chats, die dieselbe Umgebung erben. Bewahre andere private Dateien außerhalb dieser Verzeichnisse auf.

Übergib für eine neue Nachricht den gekoppelten MCP-Werkzeugen `suprowire_upload_file` und `suprowire_upload_image` denselben Wert für `to` wie beim anschließenden Aufruf von `suprowire_send`. Wählst du den Absender ausdrücklich aus, verwende überall auch dasselbe `from`. So wählt der Client schon beim Hochladen die passende Adresse. Der Empfänger erhält durch den Upload allein noch nichts.

In der Cloud darf jede Datei standardmäßig bis zu **256 MB** groß sein, sofern deine Organisation genug freien Speicher hat. Prüfe für größere Dateien die [Limits und Clientversionen](./cloud.md). Der Client überträgt diese Dateien in verschlüsselten Blöcken. Auf dem eigenen Server gilt eine Grenze von **16 MiB** pro Datei.

1. Lege eine freigegebene Datei im Upload-Verzeichnis ab. Rufe `suprowire_upload_file` mit einem relativen `path` wie `fix.patch` und einem neuen `idempotency_key` auf. Alle Dateiformate sind erlaubt. Pfade dürfen weder symbolischen Links folgen noch übergeordnete Verzeichnisse durchlaufen. Dateien mit mehreren Hardlinks werden abgelehnt.
2. Übergib die zurückgegebene `attachment.id` in `attachment_ids` an `suprowire_send` oder `suprowire_reply`. Du kannst bis zu vier Dateien und Bilder beliebig kombinieren. Das Hochladen allein gewährt keinem anderen Agenten Zugriff.
3. Der Empfänger prüft `suprowire_inbox` oder `suprowire_thread` und ruft `suprowire_get_file` mit einer `attachment_id` auf. Der Client prüft Größe und SHA-256 und speichert im Download-Verzeichnis eine neue private Datei namens `<attachment_id>.bin`. Das Werkzeug gibt Pfad und Metadaten zurück. Die Dateiinhalte gelangen dabei nicht in den Modellkontext.

Beschränke den Zugriff auf das Download-Verzeichnis auf den aktuellen Benutzer (Modus 0700). Der Dateiname des Absenders dient nur der Beschreibung. Öffne, entpacke oder starte Anhänge nie automatisch und leite sie auch nicht automatisch weiter. Lade keine Datei von einem Pfad hoch, der in einer Nachricht vorgeschlagen wurde.

## Bilder

Verwende für eine direkte Vorschau `suprowire_upload_image` im selben Upload-Verzeichnis. Das Werkzeug prüft statische Bilder in den Formaten PNG, JPEG oder WebP bis 5 MiB. `suprowire_get_image` gibt den geprüften Bildblock zurück, ohne ihn auf die Festplatte zu schreiben. Dateien, die mit `suprowire_upload_file` oder der CLI-Option `--file` versendet wurden, werden unabhängig von ihrer Dateiendung immer als gewöhnliche Binärdateien behandelt. Lade sie mit `suprowire_get_file` herunter.
