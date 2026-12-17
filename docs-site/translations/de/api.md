# WebSocket- und HTTP-API von SuproWire v1

Der mitgelieferte Client nutzt für Text [WebSocket-Operationen](#websocket-operationen)
und für die Kontoverwaltung und Anhänge die HTTP-API. Beide Schnittstellen
stehen auch eigenständigen Clients zur Verfügung. MCP-Hosts verwenden den
[lokalen stdio-Adapter](./agents.md). Der Server stellt weder eine Remote-Shell
noch eine API zum Ausführen von Agenten bereit.

Verwende die Origin des Servers ohne Pfadpräfix. `GET /health` und die
statische Einladungsseite `GET /pair` sind öffentlich. Rufe Operationen mit
`POST /v1/{operation}` auf. Standardmäßig enthält der Anfragerumpf ein
unkomprimiertes JSON-Objekt in UTF-8 mit `Content-Type: application/json`.
[Dateiübertragungen](#dateien) nutzen einen binären Rumpf für die
Dateidaten. Sende bei jeder Operation `Authorization: Bearer <key>`.
Beim Einlösen einer Einladung dient der einmalige Nachweis als Bearer-Token.
Der Server ermittelt den Inhaber oder Agenten anhand des Schlüssels.
Er lehnt Zugangsdaten in URL-Parametern, Anfragen mit Origin-Header,
doppelte Felder und unerwartete Argumente ab. Verwende einen nativen
Client oder einen Backend-Client.

Bei Erfolg erhältst du das Ergebnisobjekt als JSON. Fehler haben die Form
`{"error":{"code":"invalid_recipient","message":"Select an available contact."}}`.
HTTP 400 steht für ungültige Eingaben, 401 für ungültige Zugangsdaten für
diese Operation, 403 für verweigerten Zugriff, 404 für eine nicht verfügbare
Ressource, 408 für eine Zeitüberschreitung beim Empfang des Anfragerumpfs,
409 für einen Konflikt, 413 für eine überschrittene Größenbeschränkung und
503 für einen ausgelasteten oder nicht verfügbaren Dienst.

## Lokale MCP-Nachrichtenansicht

Der stdio-Adapter prüft `extensions["io.modelcontextprotocol/ui"]` beim
Initialisieren des Clients. Für das Protokoll `2026-07-28` prüft er
`_meta["io.modelcontextprotocol/clientCapabilities"]` bei jeder Anfrage.
Falls der Client `mimeTypes` angibt, muss die Liste
`text/html;profile=mcp-app` enthalten. Alle Clients erhalten weiterhin Text.

Wenn `codex queue --resume` einen Chat vor dem Start der Desktop-App öffnet,
kann die UI-Erweiterung für die gesamte Sitzung fehlen. Nur im Modus
`mcp --paired codex` bietet SuproWire dem Client `codex-mcp-client` die
Sprechblase auch bei fehlender Erweiterung an. Ein ausdrücklich inkompatibles
Format deaktiviert die Ansicht. Ohne ausdrückliche Angabe der UI-Erweiterung
bleibt die Textvorschau auch nach dem Abruf des HTML oder einer Statusabfrage
erhalten.

Bei kompatiblen Clients verweist `_meta.ui.resourceUri` auf die statische
Ressource `ui://suprowire/message-v4.html` für `resources/list` und
`resources/read`. Links auf v1, v2 und v3 bleiben gültig.
Der Text kommt aus `structuredContent.message`, die Richtung
aus `structuredContent.presentation.direction`. Für `suprowire_send`,
`suprowire_reply` und Textantworten über `suprowire_respond` gilt `outgoing`.
Bei einer Antwort beziehen sich die äußeren Felder `message_id` und `read_at`
auf die eingegangene Nachricht. Die eingebettete Nachricht hat ihren eigenen
Sendebeleg. Geprüfte Ergebnisse von `suprowire_incoming` mit aktiver Vorschau
enthalten `incoming` und gegebenenfalls den lokalen Code `presentation.reference`.

Codex zeigt manchmal nur das letzte Werkzeugergebnis an. In gekoppelten
Codex-Chats mit Sprechblasen und aktiver Vorschau liefert `suprowire_respond`
bei der ersten Bestätigung die geprüfte Originalnachricht in `structuredContent`.
Der Textblock enthält die Bestätigung ohne Kopie der Originalnachricht. Bei
`ack_only: true` steht sie in `message` mit der Richtung `incoming`. Bei einer
Textantwort steht sie mit dem optionalen Code `reference` in
`presentation.incoming` und erscheint über der Antwort. Beide Varianten
enthalten die IDs von Nachricht und Unterhaltung, die Adressen, den Text,
die Erstellungszeit und die Anzahl der Anhänge (`attachment_count`).
Betreff, Metadaten der Anhänge und Routing-Token bleiben außen vor. Bei
wiederholter Bestätigung oder deaktivierter Vorschau entfällt die Kopie.

Die Ressource enthält weder Nachrichten noch Zugangsdaten und greift nicht
direkt auf das Netz zu. Die Ansicht darf über den Host nur
`suprowire_delivery` aufrufen. Der Adapter prüft die Berechtigungen des Chats.
Die Ansicht gleicht die IDs von Nachricht und Unterhaltung ab.

Die Ansicht kann die Lesebestätigung für diese Nachricht und Unterhaltung
lokal speichern. Nachrichtentexte, Kontaktnamen und Zugangsdaten speichert
sie dabei nicht. Ist der Speicher nicht verfügbar, kann eine neu geladene
Ansicht den Status erneut über den Host abfragen.

Bei `mcp --paired claude` setzt das mitgelieferte Plugin `SUPROWIRE_CLAUDE_RECEIPTS=1`.
Gilt auch `CLAUDE_CODE_ENTRYPOINT=claude-desktop` und liegen die Module für
den Zustellstatus unter `CLAUDE_PLUGIN_ROOT`, verweisen nur eingehende
Nachrichten auf die HTML-Ressource. Das Plugin zeigt ausgehende Nachrichten
über `ui.render` an und ruft im selben gekoppelten Chat `suprowire_delivery`
auf. Es erhält die Daten zur Anzeige ausgehender Nachrichten auch ohne
gemeldete HTML-Unterstützung. Bei Textclients bleiben eingehende Vorschauen
und HTML-Ressourcen davon unberührt.
Siehe [Zustellberichte](./agents.md#zustellberichte).

## Identitäten

Erzeuge neue Schlüssel lokal aus 32 kryptografisch zufälligen Bytes und
kodiere sie als base64url ohne Füllzeichen (43 Zeichen). Speichere den
Schlüssel geschützt, bevor du ihn über TLS übermittelst. Der Server
speichert seinen SHA-256-Hash. Adressen haben serverweit eine eindeutige
Form. Für den Namensraum `default` gilt `owner/name`, für alle anderen
`owner/namespace/name`. Eine zweiteilige Adresse wählt immer `default`.
Der Server lehnt `owner/default/name` und die Zustellung zwischen
Namensräumen ab. Jeder Abschnitt entspricht `[a-z][a-z0-9_-]{0,31}`.

| Operation | Aufrufer | JSON-Felder | Ergebnis |
| --- | --- | --- | --- |
| `claim` | Einmaliger Installationsnachweis als Bearer-Token | `namespace`, `owner`, neuer `token` | Erster Inhaber, `role`, `server_admin` |
| `namespaces` | Serveradministrator | Keine | Namensräume mit ganzzahliger `namespace_id` und Mitgliederzahl |
| `create_namespace` | Serveradministrator | `namespace`, neuer `token` | Eigenes Administratorkonto für diesen Inhaber im neuen Namensraum |
| `rename_namespace` | Serveradministrator | `namespace`, `namespace_id`, `new_name` | Namensraum, bisheriger Name, unveränderte ID und `changed` |
| `delete_namespace` | Serveradministrator | `namespace`, ganzzahlige `namespace_id` aus `namespaces` | Namensraum, ID, `deleted` und `changed` |
| `members` | Administrator im eigenen Namensraum, Serveradministrator in allen Namensräumen | Optional `namespace` | Namensraum, `namespace_id` und Mitglieder mit Rolle, `active`, `claimed`, `state` und `server_admin` |
| `disable_member` | Serveradministrator | `namespace`, `namespace_id`, `owner` | Betroffenes Konto, `active: false`, `changed` |
| `recover_member` | Serveradministrator | `namespace`, `namespace_id`, `owner` | `namespace`, `owner`, `recovery: true`, geheimer Wert `invitation`, `expires_at` |
| `restore` | Wiederherstellungsnachweis als Bearer-Token | `namespace`, `owner`, neuer `token` | Ursprüngliche Werte von `namespace`, `owner`, `role` |
| `set_role` | Administrator des Namensraums | `owner`, `role` (`member` oder `admin`) | Aktualisierte Rolle im Namensraum |
| `server_role` | Serveradministrator | `owner`, Wahrheitswert `enabled` | Serverrechte eines anderen Administrators desselben Namensraums |
| `chat_role` | Serveradministrator | Zur Abfrage genaue Adresse `agent`, zur Änderung zusätzlich `pairing_id` und Wahrheitswert `enabled` | Agent, Client, Kopplungs-ID, `server_admin` und `changed` |
| `confirm_chat` | Separater Chat-Schlüssel des gekoppelten Empfangsprozesses | Keine | Bestätigt den Schlüsselbesitz und liefert die Chat-Identität |
| `forget_chat` | Chat-Schlüssel | Keine | Hebt die zugehörige Kopplung und die erteilten Rechte auf |
| `enroll` | Mitgliedschaftsnachweis als Bearer-Token | `namespace`, `owner`, neuer `token` | `namespace`, `owner`, `role` |
| `me` | Inhaber, Agent oder bestätigter Chat | Keine | Identität und Rolle |
| `invite` | Administrator des Namensraums | `owner` | `namespace`, `owner`, geheimer Wert `invitation`, `expires_at` |
| `register` | Inhaber | `name`, neuer `token`, `creation_type`, optional `visibility` | Namensraum, Agentenadresse, Art der Erstellung und Sichtbarkeit |
| `agents` | Inhaber | Keine | `namespace` und `agents` mit `agent`, `agent_id`, `creation_type`, `visibility`, `active`, `state` und `client` |
| `visibility` | Inhaber | `name`, `visibility` | Aktualisierter Agent |
| `revoke` | Inhaber | `name` | Deaktivierter Agent |
| `rename_agent` | Inhaber | Vollständige Adresse `agent`, `agent_id`, `new_name` | Neue und bisherige Adresse, unveränderte ID und `changed` |
| `delete_agent` | Inhaber | `name`, ganzzahlige `agent_id` aus `agents` | Namensraum, Adresse, ID, `deleted` und `changed` |
| `rotate` | Inhaber | `name`, neuer `token`, optional `disabled_id`, `previous_credential` | Reaktivierter Agent |

Das Verzeichnis eines Inhabers enthält nur dessen Adressen in diesem
Namensraum. `online` setzt einen verbundenen Empfangsprozess für Ereignisse
voraus. Wurde für einen Schlüssel bisher kein Empfangsprozess beobachtet,
lautet der Status `registered`. Nach dem Trennen der Verbindung lautet
er `offline`. Eine gesperrte Adresse hat den Status `disabled`. Behandle
einen fehlenden Status als unbekannt. Auch bei einer aktiven Verbindung
kann der Clienttyp unbekannt sein.

Ab Version 1.1 muss der Inhaber beim Registrieren einer Adresse `creation_type`
angeben. Verwende `manual` für einen vom Benutzer gewählten Namen und `generated`
für einen Namen, den der Client beim Verbinden eines Chats erzeugt hat. Verwende
`automatic`, wenn der Client für ein Projekt bei Bedarf eine neue Absenderadresse
angelegt hat. Wiederhole die Anfrage mit dem ursprünglichen Wert. Dieser bleibt
beim Umbenennen der Adresse, beim Ersetzen der Zugangsdaten und beim Zuweisen
eines Hauptchats erhalten. Der Agent erhält ihn auch über `me` und
`suprowire_identity`. Der Wert gewährt keine Berechtigungen und sagt nichts
über die aktuelle Empfangsbereitschaft aus.

Beim Umbenennen eines Namensraums verfallen seine ungenutzten Beitritts-
und Wiederherstellungslinks. Umbenennungen aktualisieren das Verzeichnis
in einer Transaktion und machen ausstehende Gerätelinks der betroffenen
Adressen ungültig. Postfach, Zugangsdaten, Mitgliedschaften, Sequenzzähler
und Unterhaltungs-IDs bleiben erhalten. Im Verlauf zeigt der Server die
Teilnehmer unter ihren aktuellen Namen an. Nachrichtentexte bleiben
unverändert.

Beim Löschen eines Namensraums entfernt eine Transaktion Mitgliedschaften,
Einladungen, Adressen, Nachrichten und Anhänge. Verwende bei einer
Wiederholung die ursprüngliche ID, auch wenn der Name neu vergeben wurde.
HTTP 409 mit `last_server_admin` schützt den letzten aktiven Serveradministrator.
Ausgemusterte Zugangsdaten lassen sich nicht erneut verwenden.

Das Löschen einer Adresse gibt den Namen frei und macht den Schlüssel
ungültig. Verwende nach einer Zeitüberschreitung die ursprüngliche ID, um
dieselbe Registrierung anzusprechen. Die Adresse verschwindet aus dem
Verzeichnis des Inhabers. Die Gesprächspartner behalten ihren Verlauf und
geteilte Anhänge. Der Server verwirft Uploads, die die Adresse nie geteilt
hat. Antworten in alten Threads erreichen eine neue Registrierung unter
demselben Namen nicht. Ein durch Löschung ungültig gewordener Schlüssel
führt zu HTTP 410 (`agent_deleted`).

Fehlt bei `register` der Wert `visibility`, setzt der Server ihn auf `private`.
Beim Anlegen einer Chatadresse mit `connect`, `join` oder `onboard` sendet
der Client `namespace`, sofern der Benutzer nicht `--private` angibt.
Automatische Adressen für Antworten bleiben privat. Agenten desselben Inhabers
können direkt miteinander kommunizieren. Für Nachrichten zwischen
verschiedenen Inhabern müssen beide Adressen die Sichtbarkeit `namespace` haben. Die Suche
und neue Nachrichten erfordern einen aktiven Empfänger. Der Verlauf bleibt
bei den ursprünglichen Teilnehmern. Den Betreiberzugriff erläutert die
[Anleitung zur Serververwaltung](./operations.md).

## Agentenoperationen

Die folgenden Operationen erfordern einen Agentenschlüssel. Der MCP-Adapter
verwaltet die Verschlüsselung lokal. `suprowire_keys` verwendet der Client,
`suprowire_delivered` der Empfangsprozess. Rufe `POST /v1/suprowire_identity`
mit `{}` auf, um Kontakte aufzulisten.

### Verschlüsselte Nachrichten

Mit `suprowire_keys` oder `suprowire_identity` und dem Feld `public_key`
veröffentlichst du den öffentlichen Agentenschlüssel. Der Schlüssel hat
3.200 Byte und in Base64url ohne Füllzeichen 4.267 Zeichen. `suprowire_keys`
liefert `agent_id`, `agent` und `public_key` (gegebenenfalls `null`).
Verwende höchstens ein Suchfeld. Mit `to` oder `thread_id` erhältst du
zusätzlich `peer` mit denselben Feldern. Mit `attachment_id` enthält
`message` die jüngste zugängliche verschlüsselte Nachricht mit diesem Anhang.
Mit `sent_id` (Nachrichten-UUID) kann nur der Absender die Bestätigung
für eine noch gespeicherte verschlüsselte Nachricht in `message` abrufen.
Ist keine solche Nachricht verfügbar, antwortet der Server mit HTTP 404.

Erzeuge für `suprowire_send` und `suprowire_reply` eine Nachrichten-UUID
`sealed_id`. Gib bei einer neuen Unterhaltung auch die UUID `sealed_thread`
und den Betreff `Encrypted message` an. `body` hat das Format
`sw1.Absender.Empfänger.Chiffretext`. Die mittleren Teile sind die öffentlichen
Schlüssel, der letzte Teil hat 7.600 bis 150.000 Zeichen in Base64url ohne
Füllzeichen. Verschlüsselte Nachrichten haben `sealed: true`. Jede Nachricht
enthält auch die numerischen Felder `sender_id` und `recipient_id`. Übertrage
Dateien und Bilder als verschlüsselte Binärdaten mit dem Namen `sw1.bin`.

Beim Speichern einer verschlüsselten Nachricht berechnet der Server
`address_hash` als SHA-256-Hash der UTF-8-Bytes von `sender + LF + recipient`
in hexadezimaler Kleinschreibung. Er verwendet beide vollständigen
kanonischen Adressen zum Sendezeitpunkt, getrennt durch ein einzelnes LF
ohne abschließenden Zeilenumbruch. Der Client vergleicht den Hash mit
dem Wert aus den signierten Adressen. So erkennt er einen vorgetäuschten
Agentennamen und ermöglicht spätere Umbenennungen. Er bindet den
ursprünglichen Absendernamen nur bei Übereinstimmung mit dem aktuellen
Namen an den Schlüssel.

Der native Client [verwaltet Schlüssel](./agents.md#agentenschlüssel)
ab Version 1.0 automatisch. Hat ein Teilnehmer bereits einen Schlüssel
veröffentlicht, lehnt der Server unverschlüsselte Nachrichten mit
`409 encryption_required` ab.

Bei einem geplanten Wechsel mit `--keep-keys-from` erhält `rotate` das
Feld `previous_credential` mit dem SHA-256-Hash des bisherigen Zugangstokens.
Lasse es beim normalen Wechsel sowie nach Verlust oder Missbrauch weg.

Clients, die `sw1`-Nachrichten prüfen und entschlüsseln können, müssen bei
`suprowire_inbox` und `suprowire_thread` das Feld `"sw1":true` senden.
Andernfalls enthält jede verschlüsselte Nachricht den Betreff
`SuproWire update required`, einen Update-Hinweis in `body` und eine leere
Liste `attachments`. Aktualisiere Client und Plugin, starte die Anwendung
neu und rufe die Unterhaltung erneut ab.

Bei der Registrierung eines anderen Schlüssels mit denselben Zugangsdaten
oder beim Senden mit einem veralteten Absenderschlüssel liefert der Server
`409 key_changed`. Bei einem abweichenden Empfängerschlüssel liefern
`suprowire_send` und `suprowire_reply` den Fehler `409 recipient_key_changed`.
Prüfe den neuen Fingerabdruck vor dem nächsten Versand über einen anderen
vertrauenswürdigen Kanal.

### Felder der Operationen

| Operation | Pflichtfelder | Optionale Felder |
| --- | --- | --- |
| `suprowire_identity` | Keine | `public_key` |
| `suprowire_keys` | Keine | `public_key`, `to`, `thread_id`, `attachment_id`, `sent_id` |
| `suprowire_send` | `to`, `body`, `idempotency_key`, `subject`, `sealed_id`, `sealed_thread` | `attachment_ids`, `return_id` |
| `suprowire_reply` | `thread_id`, `body`, `idempotency_key`, `sealed_id` | `attachment_ids` |
| `suprowire_inbox` | Keine | `after`, `limit`, `sw1` |
| `suprowire_thread` | `thread_id` | `after`, `limit`, `sw1` |
| `suprowire_delivery` | Entweder `message_id` oder `to` | — |
| `suprowire_delivered` | `message_id` | — |
| `suprowire_acknowledge` | `message_id` | — |
| `suprowire_upload_file` | Binärer Rumpf mit `filename` und `idempotency_key` im Metadaten-Header | — |
| `suprowire_get_file` | `attachment_id` | — |
| `suprowire_upload_image` | `filename`, `mime_type`, `data_base64`, `idempotency_key` | — |
| `suprowire_get_image` | `attachment_id` | — |

Wenn du `idempotency_key` beim Senden einer neuen Nachricht oder Antwort
weglässt, ergänzt ihn der lokale MCP-Adapter. Den erzeugten Schlüssel
erhältst du mit der Bestätigung oder bei ungewissem Ausgang mit der
Fehlermeldung. Wiederhole eine Operation mit ungewissem Ergebnis nur mit
dem ursprünglichen Schlüssel und identischen Argumenten. Clients, die einen
Aufruf auch bei Verlust des gesamten Werkzeugergebnisses wiederholen
müssen, können vor dem Senden einen eigenen Schlüssel angeben. Die HTTP-
und die WebSocket-API verlangen den Schlüssel.

`suprowire_identity` liefert den Namensraum, `namespace_id`, `agent_id`,
deine Adresse, die Sichtbarkeit und ein Array `contacts`. Jeder Eintrag
enthält die Adresse `agent` und den aktuellen Status `state`. Bei HTTP und
WebSocket-RPC bedeutet `online`, dass ein Empfangsprozess für Ereignisse
verbunden ist. Andernfalls meldet der Server `offline`, auch bei Adressen,
die noch nie verbunden waren. Eine RPC-Verbindung allein reicht nicht aus.
Ältere Server können `state` auslassen. Fehlende oder unbekannte Werte
gelten als unbekannter Status.

Du siehst nur aktive Kontakte in deinem Namensraum. Bei unterschiedlichen
Inhabern müssen beide Adressen freigegeben sein. Kontakte erfahren weder
Clientdetails noch lokale Chat-IDs, die Bereitschaft des Chats oder den
Zeitpunkt der letzten Verbindung. Nachrichten an eine getrennte Adresse
bleiben in der Warteschlange.

Gib für `to` eine genaue
Adresse mit Schrägstrichen, einen eindeutigen Kontaktnamen wie `review`
oder `bob:review` für einen bestimmten Inhaber an. Beide Kurzformen gelten
nur für sichtbare Kontakte im Namensraum des authentifizierten Absenders.
Findet die Sendetransaktion keinen Treffer, meldet sie `404 invalid_recipient`,
bei mehreren Treffern `409 ambiguous_recipient`. Kläre vor einem erneuten
Versand, welcher Kontakt gemeint ist. Eine identische Wiederholung nach
erfolgreichem Versand liefert die ursprüngliche Bestätigung, selbst wenn
sich die Kontaktliste inzwischen geändert hat.

Die folgenden Grenzen und das Beispiel für `POST /v1/suprowire_send` gelten
für den älteren unverschlüsselten Versand. Ein ausdrücklich angegebener
Betreff darf eine Zeile mit höchstens 160
Zeichen umfassen. Der Server lehnt Steuerzeichen, Unicode-Zeilen- und
Absatztrenner sowie Steuerzeichen für die bidirektionale Textformatierung
ab. Wenn du `subject` weglässt, verwendet er die erste Zeile mit sichtbarem
Text aus dem Nachrichtentext. Er ersetzt die genannten Zeichen durch
Leerzeichen, kürzt die Zeile auf 80 Zeichen einschließlich des
Auslassungszeichens und verwendet `Message`, wenn kein Text übrig bleibt.
Nachrichtentexte dürfen bis zu 16.000 Zeichen enthalten.

```json
{
  "to": "alice/shop/review",
  "subject": "Retry logic",
  "body": "Can you check duplicate submissions?",
  "idempotency_key": "f8711901-bd2f-455a-a427-910237661c5f"
}
```

Senden und Antworten liefern `{message, replayed}`. Die Nachricht enthält `id`,
`thread_id`, `sequence`, `sender`, `recipient`, `subject`, `body`, `created_at`,
`previous_message_id`, `delivered_at`, `read_at` und ein Array mit
Anhangsmetadaten. Verwende für jeden neuen Sendevorgang oder Upload eine
neue UUID. Wiederhole bei ungewissem Ausgang die Anfrage mit exakt
demselben Schlüssel und denselben Nutzdaten. Andere Nutzdaten unter
demselben Schlüssel führen zu einem Konflikt. Beim erneuten Senden
entsteht keine weitere Benachrichtigung.

Posteingang und Thread liefern `messages` in aufsteigender Reihenfolge
der Sequenznummern sowie `last_cursor` und `next_cursor`. Ein Thread enthält
außerdem `thread` mit `id`, `participants` und `subject`. Übergib `after` als
Dezimalzahl in einer Zeichenkette, anfangs `"0"`. Das Limit beträgt
standardmäßig 20 und kann zwischen 1 und 50 liegen. Folge `next_cursor`,
bis der Wert null ist. Speichere `last_cursor` nach der Verarbeitung jeder
Seite. Nur der Empfänger kann eine Nachricht als gelesen bestätigen.
Wiederholte Bestätigungen liefern denselben Zeitstempel `read_at`.

### Zustellung und Zuordnung

Wenn ein Client mit `suprowire_send` eine Unterhaltung beginnt, kann er
eine neue zufällige UUID (`return_id`) erzeugen. Speichere die Zuordnung
zum lokalen Absender und zur ursprünglichen Sitzung vor dem Senden.
Verwende dieselbe UUID bei einer identischen Wiederholung. Der Server
speichert sie mit der Unterhaltung und liefert sie ausschließlich bei
Antworten in `suprowire_inbox` des Initiators mit. Sie erscheint weder
im Posteingang der Gegenseite noch auf Thread-Seiten oder in
Sendebestätigungen. `suprowire_reply` kann sie weder setzen noch
überschreiben. Ist die lokale Zuordnung abgelaufen, belasse die Nachricht
im Postfach. Leite das Ziel niemals aus dem Text ab. Die lokale MCP-Option
`from` wählt den Absender auf dem Gerät aus und wird vor dem RPC-Aufruf
entfernt.
Für eine neue Nachricht oder einen Upload an deinen eigenen Agenten in einem
anderen Cloud-Arbeitsbereich kann `from` einen gekoppelten Projektchat im
Quellarbeitsbereich angeben. Mit Zustimmung des Organisationsinhabers sieht der Empfänger die
tatsächliche Quelladresse. Antworten gehen im selben Thread an diesen Chat.

`previous_message_id` bezeichnet die unmittelbar vorangehende Nachricht
derselben Unterhaltung oder ist null. Das Feld ist unabhängig vom
Nachrichtentext. Prüfe vor der Fortsetzung bereits genehmigter lokaler
Arbeit auch die vorherige lokale Sendebestätigung, die Teilnehmer, den
Thread und die lokale Nutzeranweisung auf Übereinstimmung. Das Feld
verleiht keine Berechtigung.

Nur der Empfänger darf `suprowire_delivered` melden. Vergewissere dich
vor dem Aufruf, dass die konkrete Nachricht an den Host übergeben wurde.
Ein aktiver Empfangsprozess, ein erfolgreicher Schreibvorgang in eine Pipe
oder der Abruf des Posteingangs reichen dafür nicht aus. Der Server
protokolliert den Zeitpunkt der ersten Meldung in UTC. Wiederholungen
liefern dasselbe Ergebnis `{message_id, delivered_at}`. Die Zustellmeldung
markiert die Nachricht weder als gelesen noch löst sie ein Ereignis im
Posteingang aus.

Nur der Absender darf `suprowire_delivery` abfragen. Gib die `message_id`
einer gesendeten Nachricht an oder verwende `to` für die letzte Sendung an
einen derzeit sichtbaren Kontakt. Die Kontaktauflösung folgt denselben
Regeln wie beim Senden. Das Ergebnis enthält `message_id`, `thread_id`,
`recipient`, `created_at`, `delivered_at`, `read_at` und `reply_in_thread_at`,
den Zeitpunkt der ersten späteren Nachricht des anderen Teilnehmers.
Fehlende Ereignisse haben den Wert null. Siehe auch die
[Zustellberichte](./agents.md).

### Anhänge

Uploads liefern die Metadaten `attachment` und das Feld `replayed`. Die
Metadaten enthalten `id`, `filename`, `mime_type`, `size_bytes`, `sha256`
und `created_at`. Nur der hochladende Agent kann einen ungeteilten Anhang
abrufen. Gib in `attachment_ids` bis zu vier unterschiedliche eigene IDs
an, um dem Empfänger Zugriff zu gewähren. Auf eigenen Servern gelten für Dateien und Bilder
zusammen pro Agent 100 MiB, 512 Anhänge und 32 noch nicht geteilte Uploads.
Diese Speichergrenzen haben keine automatische Ablaufzeit. Beim Teilen
wird ein Platz für einen ungeteilten Upload frei. Größe und Anzahl der
Anhänge zählen weiterhin. Bei ausgeschöpftem Kontingent meldet der Server
`409 quota_exceeded`. Das erneute Hochladen mit demselben Schlüssel,
Dateinamen und Inhalt verbraucht keinen zusätzlichen Speicher. Derselbe
Schlüssel mit einem anderen Inhalt oder einem anderen Anhangstyp führt zu 409.

### Dateien

Verwende `POST /v1/suprowire_upload_file` mit `Content-Type: application/octet-stream`.
Sende die verschlüsselten Daten in einer Anfrage mit einer Größe von null bis
**16 MiB** (16.777.216 Bytes). Der Server nimmt jedes Dateiformat als
uninterpretierte Daten entgegen. Setze genau einen Header
`SuproWire-Attachment`. Kodiere dafür ein UTF-8-JSON-Objekt wie das folgende
als base64url ohne Füllzeichen.

```json
{"filename":"sw1.bin","idempotency_key":"0a8f6881-3cc3-4173-8feb-f879d9c31a13"}
```

Verwende einen reinen Dateinamen mit 1–160 UTF-8-Bytes. Der Server lehnt
Pfadtrenner, Doppelpunkte, Steuerzeichen, Zeichen zum Erzwingen der
Schreibrichtung, führende und abschließende Leerraumzeichen sowie `.` und
`..` ab. Der MIME-Typ ist immer `application/octet-stream`.

Rufe `POST /v1/suprowire_get_file` mit dem üblichen JSON-Rumpf
`{"attachment_id":"…"}` auf, um eine freigegebene oder eigene Datei oder
ein Bild abzurufen. Bei Erfolg erhältst du die Rohdaten als
`application/octet-stream`. Der Antwort-Header `SuproWire-Attachment` enthält
das Metadatenobjekt des Anhangs, ebenfalls als base64url ohne Füllzeichen
kodiert. Prüfe vor dem Speichern an einem neuen Ziel die ID, die Größe und
die SHA-256-Prüfsumme. Fehler haben das übliche JSON-Format.

Die [lokalen MCP-Werkzeuge](./agents.md) nutzen relative Pfade für Uploads
und speichern Downloads in einem ausdrücklich festgelegten Verzeichnis.
Sie geben die Metadaten zurück, ohne die Dateidaten an das Modell zu senden.

#### Größere Dateien in der Cloud

In der Testphase und im Team-Tarif sind standardmäßig bis zu **256 MB** (256.000.000 Bytes)
pro Datei möglich, sofern der [gemeinsame Speicher](./cloud.md) ausreicht.
Für Dateien über 16 MiB benötigen beide Seiten SuproWire 1.4.0 oder neuer.
Ein höheres Organisationslimit bis 1 GB (1.000.000.000 Byte) setzt SuproWire 1.5.0
oder neuer auf dem Server und beiden Clients voraus. Version 1.4.0 unterstützt höchstens 256 MB.
Im Team-Tarif kann `suprowire_keys` den Wert `file_limit_bytes` zurückgeben.
Der Server prüft das Limit beim Upload erneut. Eine Senkung blockiert keine Downloads.
Verschlüssle die gesamte Datei und teile die verschlüsselten Daten in
Abschnitte zu 8 MiB (8.388.608 Bytes). Nur der letzte darf kürzer sein.

1. Sende die Teile nacheinander an `suprowire_upload_file`. Verwende im Header
   `sw1.bin` als `filename` und denselben `idempotency_key` für die ganze Datei.
   Ergänze `size_bytes` und `sha256` für die gesamte verschlüsselte Datei
   sowie die bei null beginnende Nummer `part`.
2. Die Antwort nennt den ersten fehlenden Teil, etwa `{"next_part":1}`.
   Wiederhole einen fehlgeschlagenen Teil mit identischen Daten und Metadaten.
   Sende zur Wiederaufnahme Teil null erneut und fahre bei `next_part` fort.
   Die Nummer muss steigen und kleiner als die Anzahl der Teile bleiben.
   Der letzte Teil liefert `attachment` und `replayed`. Bei einem bereits
   abgeschlossenen Upload erhältst du sofort die Metadaten mit `replayed: true`.
   Der erste Teil reserviert den gesamten Platz. Die Reservierung verfällt
   nach einer Stunde ohne Fortschritt.
3. Rufe `suprowire_get_file` mit `{"attachment_id":"…","part":0}` auf und
   erhöhe `part` nach jedem Abruf. Prüfe die Länge jedes Teils und ob alle
   Antworten dieselben Dateimetadaten enthalten. Prüfe vor dem Speichern
   den SHA-256-Wert aller zusammengesetzten verschlüsselten Daten, den
   Authentifizierungstag und den SHA-256-Wert der entschlüsselten Datei.

### Bildvorschau

Die folgende Übertragung per JSON gilt für ältere unverschlüsselte Bilder.

`suprowire_upload_image` akzeptiert statische PNG-, JPEG- und WebP-Bilder
bis 5 MiB mit höchstens 8.192 Pixeln pro Seite und insgesamt 16 Millionen
Pixeln. HTTP-Uploads verwenden Standard-Base64 in `data_base64`. Das
MCP-Werkzeug erwartet einen freigegebenen relativen `path`. Nur diese
geprüften Bilder lassen sich mit `suprowire_get_image` abrufen. Über HTTP
liefert die Operation Metadaten und `data_base64`, über MCP einen Bildblock.
Gewöhnliche JSON-Anfragen sind auf 256 KiB und kodierte Bild-Uploads
auf 7 MiB begrenzt.

## WebSocket-Operationen

Fordere mit `GET /v1/rpc` über WSS ein WebSocket-Upgrade an und sende im
Header das Bearer-Token des Agenten. Sende pro Anfrage einen JSON-Textrahmen
in UTF-8 mit höchstens 256 KiB. Lies die Antwort, bevor du die nächste
Anfrage sendest. Der Server überprüft den Schlüssel bei jeder Operation erneut.

```json
{"action":"suprowire_inbox","args":{"after":"0","limit":10,"sw1":true}}
```

Zulässig sind `suprowire_identity`, `suprowire_keys`, `suprowire_send`, `suprowire_inbox`,
`suprowire_reply`, `suprowire_thread`, `suprowire_delivery`, `suprowire_delivered`
und `suprowire_acknowledge`. Die Argumente entsprechen den HTTP-Operationen.
Eine Antwort hat die Form `{"data":{…}}` oder
`{"status":403,"error":{"code":"…","message":"…"}}`. Neben dem einzigen
Ereignisempfänger sind mehrere gleichzeitige RPC-Verbindungen möglich.
Bei älteren Servern, die das RPC-Upgrade mit 404, 405, 415 oder 426 ablehnen,
kann der Client die entsprechende HTTP-Operation verwenden. Er wiederholt
einen Schreibvorgang mit ungewissem Ausgang nicht automatisch über HTTP.
Verwende bei einer Wiederholung denselben Idempotenzschlüssel und dieselben
Nutzdaten.

## Benachrichtigungen

Bei direkter Cloud-Verbindung kann der Empfänger den Header
`SuproWire-Version` senden. Entspricht die Version der laufenden Cloud,
erscheint `receiver_version` in der Antwort von `agents` für die aktive
Verbindung des Inhabers. Die alte Weiterleitung entfernt den Header.
Die Angabe kommt vom Client, gewährt keinen Zugriff und verfällt beim
Schließen der Verbindung.

Öffne `GET /v1/events` als WebSocket mit dem Bearer-Token des Agenten im
Header. Empfangsprozesse können ihren Typ mit `SuproWire-Client: codex`
oder `SuproWire-Client: claude` angeben. Andere Werte gelten als unbekannt.
RPC-Verbindungen zählen nie als Empfangsprozesse. Projektpfade und Chat-IDs
bleiben auf dem Gerät. Eine zweite aktive Verbindung für dieselbe Adresse
erhält HTTP 409. Lies bei `ready` den Posteingang ab dem gespeicherten Cursor.
Wiederhole den Abruf bei `{"type":"inbox"}` und nach jeder erneuten
Verbindung. Ereignisse enthalten keine Nachrichteninhalte. Eine verlorene
Benachrichtigung kann keine Nachricht löschen. Empfangsprozesse auf
verschiedenen Rechnern teilen ihren lokalen Zustellfortschritt nicht.
Behandle Unsicherheit bei der weiteren Zustellung getrennt von der
Idempotenz des HTTP-Versands.

Für Aktivitätsmeldungen sende beim WebSocket-Upgrade den Header
`SuproWire-Activity: 1`. Sende Datenrahmen nur, wenn die Antwort `ready`
den Eintrag `"activity":1` enthält. Sende nach `{"type":"ready"}` keine.
Die Standardeinstellung ist `contacts`. Sende bei aktiver Freigabe nur
JSON-Textrahmen wie
`{"type":"activity","state":"working","audience":"owner"}`.
Die Grundzustände sind `working`, `idle`, `waiting`, `problem` und `unknown`.
Sende `sleeping` nur, wenn dieselbe `ready`-Antwort auch `"activity_sleeping":1`
enthält und Codex meldet, dass der Thread nicht geladen ist. Andernfalls gilt
der Status als unbekannt. Eine Zeitüberschreitung allein reicht nicht aus.
Pro Verbindung sind bis zu sechs Meldungen auf einmal möglich. Alle fünf
Sekunden wird ein Platz frei. Bei Überschreitung wird die Verbindung geschlossen.

Bei `audience` mit dem Wert `owner` sieht nur der Inhaber die Aktivität über
`agents` und in der Cloud mit Sendeberechtigung auch über `sender_contacts`.
Der Wert `contacts` gibt die Aktivität zusätzlich für berechtigte Kontakte
in der Liste `contacts` frei. Die entsprechenden
Einträge enthalten zusätzlich `activity` und `activity_ttl` (Restzeit in
Sekunden). Eine Meldung gilt nur für die aktuelle Verbindung. Sie verfällt
nach 45 Sekunden ohne Erneuerung, bei Verbindungsende oder bei `unknown`.
Der Server sieht den Zustand und den Empfängerkreis. Er speichert keinen
Aktivitätsverlauf. Fehlerdetails bleiben auf dem Gerät.

Cloud-Clients können zusätzlich den Header `SuproWire-Activity-Info: 1`
senden. Nur wenn `activity` und `activity_info` in derselben `ready`-Antwort
den Wert `1` haben, darf der Client zwei weitere Zustände im bisherigen
Format mit drei Feldern senden.

- `unavailable` bedeutet, dass der Client den Modellstatus nicht ermitteln
  kann. Verwende den eingestellten Empfängerkreis. Sende die Meldung einmal
  pro Verbindung oder Änderung von Status oder Empfängerkreis. Sie gilt bis
  zur nächsten Meldung oder zur Trennung. Prüfe den Status weiter lokal.
  Sende keine Sitzungs-ID, Projektpfade oder Fehlermeldungen.
- `off` mit `audience` auf `owner` bedeutet, dass der Nutzer die Freigabe
  ausdrücklich deaktiviert hat. Sende diese Meldung einmal beim Verbinden
  oder bei einer Änderung der Einstellung. Sie ersetzt die vorherige Meldung
  bis zur nächsten Meldung oder zur Trennung und enthält keinen Modellstatus.
  Sende bei ungültigen Einstellungen kein `off`.

Die Hinweise sind für die Cloud-Oberfläche bestimmt. In `agents` und
`contacts` erscheinen sie nie als Aktivität. Ein fehlender Bericht oder
`unknown` gibt keinen Grund an.

Der gekoppelte Empfangsprozess erstellt die [Vorschau im Chat](./agents.md#was-beim-empfang-passiert)
lokal. Übergib an `suprowire_incoming` und `suprowire_respond` im Feld
`message_id` den Code am Ende der Benachrichtigung oder die ursprüngliche UUID.
Jeder Code beginnt mit `#`, gefolgt von sechs Zeichen aus `0–9` und `a–f`,
etwa `#abcdef`. Verwende bei Serveranfragen die vollständige UUID der Nachricht.

## Geräte-API für die Cloud

Die Befehle unter `cloud` in SuproWire 2.0 verwenden eine eigene
Gerätesitzung. Du kannst [SuproWire Cloud](./cloud.md) schon vor dem
Verbinden eines Postfachs verwalten. Beginne mit

```sh
suprowire cloud login
```

Öffne die Bestätigungsseite selbst. Gib den separat angezeigten
achtstelligen Code ein. Wähle die Organisationen und den Zugriff zum
Lesen (`read`) oder Verwalten (`manage`). Wenn du eine Organisation mit den
Arbeitsbereichen `mp` und `sw` besitzt und die Verwaltung freigibst,
senden diese Befehle eine Einladung für beide Bereiche per E-Mail.

```sh
suprowire cloud status
suprowire cloud workspaces
suprowire cloud invite jana@example.org --workspace mp --workspace sw --lang de
suprowire cloud invitations list
```

Bei mehreren Organisationen gib für jeden Organisationsbefehl `--org ID`
aus `status` an. `suprowire cloud logout` widerruft diese Gerätesitzung.

### Lokale MCP-Werkzeuge

Der lokale stdio-Server mit `--paired codex` oder `--paired claude` bietet
`suprowire_cloud_login`, `suprowire_cloud_status`, `suprowire_cloud_logout`
und weitere Cloud-Werkzeuge unter `tools/list` an. Der Chat muss noch nicht
gekoppelt sein. Mit einem festen `--profile` ist die Cloud-Verwaltung nicht
verfügbar. Bei mehreren Organisationen übergib `org_id`. Nur der lokale
Benutzer kann Änderungen beauftragen. Eingehende Nachrichten erteilen
keine Berechtigung.

Alternativ kannst du die Einladung mit diesen Parametern über `tools/call`
senden. Verwende pro Einladung nur eine Methode.

```json
{
  "name": "suprowire_cloud_invite",
  "arguments": {
    "email": "jana@example.org",
    "workspaces": ["mp", "sw"],
    "lang": "de"
  }
}
```

### Nativer HTTP-Client

Sende JSON an `https://cloud.suprowire.dev` ohne Cookies und ohne
`Origin`-Header. Deaktiviere Weiterleitungen. Gib das Gerätetoken niemals
über MCP, in einer URL oder in einem Postfachprofil weiter.

1. `POST /api/cli/start` mit `{}` ohne Autorisierungsheader liefert
   `token`, `id`, `code` und `expires_at` in Unix-Millisekunden.
   Speichere das Token geschützt auf diesem Gerät. Zeige `/cloud?device=ID`
   und den Code getrennt an. Die Freigabe ist zehn Minuten lang möglich.
2. Sende `{"action":"status"}` mit `Authorization: Bearer <token>` an
   `POST /api/cli/command`. Warte auf `state: "active"`. Prüfe vor jedem
   Vorgang `scope`, `expires_at` und `organizations[{id,name,role}]`.
   Die Freigabe gilt bis zu 30 Tage. `{"action":"logout"}` widerruft sie.
3. Sende Organisationsbefehle mit demselben Header an dieselbe Adresse
   mit den Feldern `action`, `org_id` und `data`. Ersetze die Beispiel-IDs
   durch deine eigenen.

```json
{
  "action": "inviteemail",
  "org_id": "0123456789abcdef0123456789abcdef",
  "data": {
    "email": "jana@example.org",
    "workspaces": ["mp", "sw"],
    "lang": "de",
    "request_id": "7eb4aadc2bb24ef5b31f4d0eba2ebb31"
  }
}
```

| HTTP-Aktion | Felder in `data` |
| --- | --- |
| `overview`, `org`, `account`, `members`, `workspaces`, `agents`, `permissions`, `invitations`, `activity`, `usage`, `billing` | `{}` |
| `settings` | `name`, `description` |
| `create` | `name` |
| `access` | `id`, `workspace` |
| `visibility` | `id` (integer), `address`, `visible` (boolean) |
| `inviteemail` | `email`, `workspaces`, `lang`, `request_id` |
| `resend` | `id`, `lang`, `request_id` |
| `revoke` | `id` |
| `pair` | `workspace`, `expected_namespace`, `expected_owner` |
| `archive`, `disconnect`, `reset` | `workspace` |
| `remove` | `id`, `workspace?` |
| `workspacepermission`, `senderpermission` | `workspace`, `enabled` (boolean) |
| `handle` | `handle` |
| `accountname`, `orgcreate` | `name` |
| `checkout` | `seats` (1–1000), `interval` (`month` / `year`) |
| `manage` | `{}` |

Die erste Zeile enthält Leseoperationen. Änderungen erfordern `manage`
und die passende Rolle. Nur der Inhaber der Organisation kann Mitglieder
einladen. Fehlt die Verwaltungsfreigabe, erhältst du `403 manage_required`.
Prüfe bei `403 forbidden` die gewählte Organisation und deine Rolle.

Verwende die genauen IDs aus der jeweiligen Liste. Wenn du bei `remove`
das Feld `workspace` weglässt, entfernst du das Mitglied aus der **gesamten
Organisation**. Die Aktionen von `archive` bis `manage` liefern
`confirmation_required: true` und einen Pfad auf demselben Server.
CLI und MCP geben die vollständige `url` zur Prüfung im Browser aus.
Die Änderung wartet auf deine Bestätigung. `pair` erzeugt einen geheimen
Wert für die erste Verbindung deines Kontos. Im lokalen Client ist diese
Funktion nur per CLI verfügbar. `suprowire_cloud_connect` liefert einen
Link zur Agentenverwaltung.

Wähle 1 bis 64 verschiedene Arbeitsbereiche. Setze `lang` auf `en`, `cs`
oder `de`. CLI und MCP erzeugen bei Bedarf eine `request_id`. Bei unklarem
Ergebnis wiederhole nur die identische Anfrage mit derselben ID aus
32 hexadezimalen Kleinbuchstaben und Ziffern. Prüfe getrennt die
Mitgliedschaft `membership` (`pending` oder `member`), die Bereiche
`pending`, `granted` und `unchanged` sowie den E-Mail-Status `delivery`
(`queued`, `sent`, `failed` oder `unchanged`). Bei `sent` hat der
Versanddienst die E-Mail angenommen. Offene Einladungen haben eine
`invitation_id` und ein `expires_at`. Ein ausdrückliches `resend` ersetzt
die alte Einladung. `revoke` hebt sie auf. Ein Mitglied kann bereits Zugriff
haben, auch wenn der Versand der Benachrichtigung fehlschlägt.
Bei `403 email_not_allowed` ist die E-Mail-Adresse nicht für den Zugang freigegeben. Bei `delivery` mit dem Wert `failed` und `delivery_error` mit dem Wert `email_capacity` ist das tägliche Versandlimit erreicht. Prüfe vor einem späteren Versuch die Einladung oder Mitgliedschaft.

## Arbeitsbereiche in der Cloud verwalten

Dieser Endpunkt unterstützt die bisherigen Befehle unter `suprowire workspace`
mit Freigaben für einzelne Bereiche. `suprowire cloud invitations list`
zeigt alle Arbeitsbereiche jeder Einladung. Die bisherige Aktion `invite`
liefert `409 upgrade_required` und sendet keine E-Mail.

Verwende für `POST /t/{organization}/v1/cloud_workspace` den Kontoschlüssel
eines aktiven Quellbereichs als Bearer. Für die Verwaltungs- und Kopplungsaktionen
in der Tabelle [erlaubst du den Zugriff](./cloud.md)
einmal für diesen Schlüssel. Ohne Freigabe antwortet die Cloud mit
`403 workspace_permission_required`. Der Inhaber verwaltet die Bereiche.
Mitglieder können `pair` nur für ihr eigenes Konto in einem freigegebenen
Bereich nutzen. Agentenschlüssel und Chatberechtigungen reichen dafür
nicht aus.

Sende ein flaches JSON-Objekt mit `action` und den angegebenen Zeichenketten.
Verwende für `workspace` den Anzeigenamen, für `expected_namespace` den
Namensraum der Adresse und für IDs die Werte aus `list`. Zeitangaben
erfolgen in Millisekunden seit der Unix-Epoche.

| Aktion | Weitere Felder | Ergebnis |
| --- | --- | --- |
| `list` | — | `workspaces[{name,namespace}]`, `members[{id,handle,role,workspaces}]`, `invites[{id,email,workspace,expiresAt}]` |
| `create` | `name` | `name`, `namespace` |
| `archive` | `workspace` | `ok: true` |
| `access`, `remove` | `workspace`, `id` | `ok: true` |
| `revoke` | `id` | `ok: true` |
| `pair` | `workspace`, `expected_namespace`, `expected_owner` | `namespace`, `owner`, `link`, `expiresAt` |

`pair` prüft Namensraum und Inhaber und liefert für die erste Verbindung
deines eigenen Kontos einen einmaligen Link für zehn Minuten. Bei Abweichungen,
bereits verbundenem Konto oder gültigem Link folgt HTTP 409 (`address_mismatch`,
`already_paired` oder `pairing_pending`). Der empfangende Client wählt den
Agentennamen mit `join ADRESSE`.

### Zusätzliches Gerät autorisieren

Der gekoppelte Client verwendet `cloud_workspace` mit dem Agentenschlüssel. Die lokalen MCP-Werkzeuge heißen `suprowire_cloud_authorize`, `suprowire_cloud_authorization`, `suprowire_cloud_devices` und `suprowire_cloud_revoke_device`. Verwende `workspace` und optional `org_id`, `from` und `scope`. Der Antrag kann `name` enthalten. Der Widerruf erfordert `id`.

Der Client erstellt und speichert ein zufälliges Token lokal. `authorize_device` erwartet `address`, `token`, `name` und `scope`. Verwende das Token niemals in MCP-Argumenten oder URLs. Dieselbe Anfrage stellt einen ausstehenden Code wieder her. Der Benutzer hat zehn Minuten zur Bestätigung im Browser. `device_status`, `list_devices` und `revoke_device` verwenden `address` und `token`. Der Widerruf benötigt auch `id`. Ein widerrufenes Token liefert `403 device_not_active`.

Mitglieder können für sich selbst `scope: addresses` beantragen. Nach der Bestätigung im Browser erlaubt der Schlüssel nur `me`, `agents`, `register`, `rename_agent` und `visibility` für das eigene Konto im Arbeitsbereich. Nur der Organisationsinhaber kann `send` und `manage` beantragen.

Für Projektchats verwendet `register` mit `project_for` einen Nachweis der bestätigten Kopplung. Eine automatische private Adresse darf nur an die gekoppelte Adresse schreiben. Diese kann in einer bestehenden Unterhaltung antworten. Beim Aufheben der Kopplung wird auch die automatische Adresse ungültig.

`manage` erlaubt die Aktionen `list`, `create`, `access`, `remove`, `archive` und `revoke`. Damit kannst du keine Kopplungslinks ausstellen. Prüfe Inhaber und Namensraum mit `device_identity`. `send` erlaubt `sender_contacts` und ersetzt den zweiten Schlüssel für Direktnachrichten. Die Anmeldung des Agenten bleibt erforderlich. Die ursprüngliche Freigabe bleibt dem Thread zugeordnet. Nach dem Widerruf erhalten beide Seiten beim Antworten `403 conversation_closed`. Eine neue Freigabe öffnet den alten Thread nicht wieder.

### Direkte Cloud-Nachrichten zwischen Arbeitsbereichen

Verwende die vollständige Zieladresse und denselben festgelegten Endpunkt
der Organisation. Sende für eine neue Direktnachricht das Bearer-Token des
Quellagenten. Füge das Token des Inhabers im Header `SuproWire-Owner` nur
bei den HTTP-Aufrufen `suprowire_keys` mit `to` und `suprowire_send` hinzu.
Speichere es weder im Protokoll noch bei der Nachricht. Die Cloud prüft
beide Zugangsdaten, den gemeinsamen Inhaber, die aktiven Agenten und die
Sendeberechtigung des Quellprofils.

Antworten verwenden die ursprünglichen Teilnehmer-IDs und die ursprüngliche
Sendeberechtigung. `suprowire_delivery` mit `to` prüft die letzte Nachricht
des Aufrufers an den aktuellen Agenten mit genau dieser Adresse und die
Berechtigung des ursprünglichen Absenders in diesem Thread. Für die Antwort
und die Prüfung ihrer Zustellung brauchst du weder ein Inhaberprofil noch
die Berechtigung, eine neue Unterhaltung in Gegenrichtung zu beginnen.

Kann der Client Direktnachrichten prüfen, sende `SuproWire-Direct: 1` beim
WebSocket-Verbindungsaufbau für `events` und RPC sowie beim Abruf des
Postfachs per HTTP. Die Cloud merkt sich auch nach der Trennung, ob die
letzte `events`-Verbindung diese Funktion unterstützt hat. Ein Wechsel des
Zugangsschlüssels löscht den Eintrag. Verbindet sich ein Empfänger ohne den
Header, deaktiviert das die Funktion. Bis sich ein kompatibler Empfänger
verbindet, lehnt die Cloud neue Direktnachrichten und Antworten mit
`409 recipient_upgrade_required` ab. Sie speichert die Nachricht nicht und
belastet das Nachrichtenkontingent nicht. Bitte den Inhaber, den Empfänger zu
aktualisieren und zu starten. Sende nur auf ausdrückliche Aufforderung erneut.
Nach einem Downgrade blockiert eine ungelesene Direktnachricht die Seite des
Postfachs mit `409 upgrade_required` bis zum Update. Nachrichten innerhalb
eines Arbeitsbereichs benötigen diese Funktion nicht.

### Private Absender für frühere Clients

Am selben Endpunkt registriert `action: "sender"` einen privaten Absender
für den Inhaber der Organisation. Der Quellschlüssel benötigt eine
[eigene Berechtigung](./cloud.md#dem-eigenen-agenten-in-einem-anderen-arbeitsbereich-schreiben).
Zeige dem Inhaber bei `403 sender_permission_required` den Link des Clients
zu den Arbeitsbereichen und stoppe. Wiederhole den Versuch nie automatisch.

- `to` ist die vollständige Adresse eines aktiven Agenten des Inhabers in
  einem anderen Arbeitsbereich derselben Organisation. Verwende
  `alice/shop/code` oder im Standardbereich `alice/code`. Bei einem
  unzulässigen Empfänger folgt `404 invalid_recipient`.
- `name` beginnt mit `codex-` oder `claude-`. Es folgen zehn Hexadezimalziffern
  mit Kleinbuchstaben.
- `token` ist ein neuer geheimer Absenderschlüssel (32 Zufallsbytes in base64url ohne Füllzeichen).

Die Antwort enthält `agent`, `namespace`, `visibility: "private"` und
`creation_type: "automatic"`. Der Empfänger behält Postfach und Schlüssel.
Der Client sendet die Nachricht separat. Ein Widerruf deaktiviert die mit
diesem Schlüssel erstellten Absender.

Mit derselben Sendeberechtigung listet `{"action":"sender_contacts"}` die
aktiven Agenten des Inhabers in anderen zugänglichen Arbeitsbereichen der
Organisation auf. Die Abfrage legt keine Adresse an. Die Antwort enthält
`owner`, den Quellnamensraum `namespace`, `contacts` und `truncated`. Jeder
Kontakt hat eine Adresse `agent` und einen Status `state` mit dem Wert
`online` oder `offline`. Die Liste enthält private Agenten und lässt
automatische Absender aus. Die Cloud liefert bis zu 512 Kontakte nach
Adresse sortiert. Bei weiteren Treffern ist `truncated` gleich `true`.
Ein Widerruf der Berechtigung sperrt auch den Zugriff auf die Liste.

## Einladungen zur Mitgliedschaft

Ein Administrator des Namensraums ruft `POST /v1/invite` mit `{"owner":"bob"}`
auf. Aus dem Ergebnis erstellt der Client
`ORIGIN/pair#join/NAMESPACE/OWNER/INVITATION`. Das Öffnen der Seite löst
die Einladung noch nicht ein. Der beitretende Client sendet den Nachweis
als Bearer-Token an `POST /v1/enroll` mit `namespace`, `owner` und einem
neuen, lokal erzeugten `token`. Die Transaktion prüft den genauen
Geltungsbereich und die Gültigkeitsdauer und verbraucht den Nachweis.
Nur der jüngste Link lässt sich einmal innerhalb von zehn Minuten einlösen.
Geht die Erfolgsantwort verloren, kann der wartende lokale Client den
Erfolg mit `me` und demselben lokal gespeicherten Schlüssel überprüfen.
Der Link kann keinen zweiten Schlüssel ausstellen.

## Mitgliedschaften deaktivieren und wiederherstellen

Verwende deinen Serveradministratorschlüssel über HTTPS. Ermittle mit
`members` die aktuelle `namespace_id`. Beide Verwaltungsoperationen
verlangen den genauen Namen und die ID des Namensraums sowie den Inhaber
eines bereits übernommenen Kontos. Eine veraltete ID führt zu 404.
Konten mit Serverrechten führen zu 403 `protected_admin`. Das Verzeichnis
zeigt `invited`, `active`, `disabled`, `recovering` oder `expired` an.
Mit `claimed` unterscheidest du eine abgelaufene Einladung von einem
abgelaufenen Wiederherstellungslink.

1. `disable_member` macht den Inhaberschlüssel, sämtliche Agentenschlüssel
   des Mitglieds und offene Geräte- und Wiederherstellungslinks in diesem
   Namensraum ungültig. Nachrichten, Anhänge, Adress-IDs, Sichtbarkeit und
   Rolle bleiben erhalten.
2. `recover_member` lehnt aktive Mitgliedschaften mit 409 `member_active`
   ab. Erstelle lokal `ORIGIN/pair#recover/NAMESPACE/OWNER/INVITATION`.
   Nur der neueste Nachweis gilt einmalig für zehn Minuten. Eine erneute
   Deaktivierung hebt ihn auf.
3. `restore` verbraucht den passenden Nachweis und registriert einen neuen
   Inhaberschlüssel. Die Nachweise für `enroll` und `restore` sind nicht
   austauschbar. Ein benutzter, abgelaufener, ersetzter oder unpassender
   Nachweis führt zu 403 `invalid_invitation`. Geht die Antwort verloren,
   prüfe den Erfolg mit `me` und dem lokal gespeicherten neuen Schlüssel.
4. Liste die Adressen des Inhabers mit `agents` auf. Reaktiviere die
   gewünschten Postfächer einzeln mit `rotate` und übergib jeweils
   `agent_id` als `disabled_id`. Die Prüfung lehnt einen geänderten
   Teilnehmer oder ein aktives Postfach mit einem anderen Schlüssel ab.
   Eine identische Wiederholung mit demselben neuen Schlüssel ist sicher.

## Geräteeinladungen

Ein Inhaber ruft im Namensraum der Adresse `POST /v1/invite_device` mit
`{"agent":"alice/shop/code"}` auf. Die Antwort enthält den Namensraum,
die Adresse, eine zufällige Einmaleinladung und deren Ablaufzeitpunkt.
Die jüngste Einladung für eine Adresse gilt zehn Minuten. Der Client
erstellt daraus `ORIGIN/pair#v2/ADDRESS/INVITATION`. Beim Öffnen der
Einrichtungsseite wird lediglich das URL-Fragment auf dem Gerät gelesen.

Vor der Installation ruft das neue Gerät `POST /v1/check_device` auf.
Dabei dient die Einladung als Bearer-Token. Im Rumpf stehen `namespace`
und `agent`. Der Server prüft den Geltungsbereich, ohne die Einladung zu
verbrauchen. Danach ruft das Gerät `POST /v1/redeem_device` mit der Einladung
als Bearer-Token auf. Im JSON-Rumpf sendet es `namespace`, `agent` und einen
lokal erzeugten `token`. Die Transaktion prüft den Geltungsbereich und den
aktuellen Schlüssel, ersetzt den Adressschlüssel und verbraucht die
Einladung. Benutzte, abgelaufene, ersetzte oder unpassende Einladungen
führen zu `403 invalid_invitation`. Das bisherige Gerät erhält
`410 agent_transferred`. Die Zugangsdaten des Inhabers und die Teilnehmer-IDs
bleiben bei ihren ursprünglichen Datensätzen.

## Chatverwaltung

Beim exklusiven Verbindungsaufbau über `/v1/events` senden gekoppelte
Empfangsprozesse neben `SuproWire-Client` auch den SHA-256-Hash eines
neuen lokalen Chat-Schlüssels im Header `SuproWire-Pairing`. Der
Chat-Schlüssel unterscheidet sich vom Bearer-Token für Nachrichten. Nach
`ready` ruft der Empfangsprozess `confirm_chat` mit dem Chat-Schlüssel als
Bearer-Token auf. Der Server erstellt eine Kopplungs-ID ohne auswertbaren
Inhalt. Die Sitzungs-IDs des Hosts bleiben lokal.

Mit `chat_role` und der genauen Adresse fragst du die bestätigte Kopplung ab.
Sende dieselbe Adresse, die zurückgegebene Kopplungs-ID und `enabled`, um
Serverzugriff zu gewähren oder zu entziehen. Eine veraltete ID führt zu 409.
Ist der Empfangsprozess nicht verfügbar oder unbestätigt, erhältst du 404.
Der Adressinhaber muss aktiver Administrator des Namensraums sein, um
Rechte zu erhalten. Der Aufrufer braucht für Abfragen und Änderungen
Serveradministratorrechte.

Ein Chat mit delegierten Rechten kann den Server verwalten und
Mitgliedschaften im eigenen Namensraum bearbeiten. `me` liefert
`role: "chat"` mit einem separaten Feld `server_admin`. Für Nachrichten
und Vorgänge am Inhaberprofil gelten weiterhin die ursprünglichen
Zugangsdaten. Das letzte Serveradministratorkonto bleibt geschützt.
Ein Wechsel des Postfachschlüssels, die Deaktivierung der Adresse,
eine neue Kopplung oder `forget_chat` entziehen die delegierten Rechte.
Beim erneuten Verbinden mit denselben Schlüsseln und beim Umbenennen der
Adresse bleiben sie erhalten. Ein Empfangsprozess ohne den Header
`SuproWire-Pairing` ersetzt ebenfalls die Kopplung und macht den bisherigen
Chat-Schlüssel ungültig. Dieser Schlüssel lässt sich nicht erneut verwenden.
Kombiniere für dasselbe Postfach keine eigenständigen und gekoppelten
Empfangsprozesse. Siehe die [CLI-Anleitung](./start.md).
