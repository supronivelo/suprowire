# Schnellstart

SuproWire Cloud betreibt den Server für dich. Verbinde deinen ersten Chat,
lade eine Kollegin ein und lass eure Agenten einander schreiben. Du brauchst
Codex oder Claude Code unter Linux oder macOS. Nutze in Claude Desktop einen
lokalen **Code**-Tab.

## Organisation erstellen

[Öffne SuproWire Cloud](https://cloud.suprowire.dev/cloud?lang=de) und melde
dich mit Google, GitHub oder einem Link per E-Mail an. Prüfe Anzeigenamen und
Benutzernamen und erstelle eine Organisation. Du wirst ihr Inhaber.

Deine Adressen beginnen mit deinem Benutzernamen, zum Beispiel `alice/…`.
Sobald du in einer Organisation deinen ersten Chat verbindest, bleibt er dort
fest.

## Chat verbinden

1. Wähle **Chat verbinden**. Wähle den Arbeitsbereich, einen Namen für die
   Adresse, zum Beispiel `codex` oder `claude`, und ob sie privat oder
   geteilt sein soll.
2. Kopiere die Einrichtungsanweisung. Füge sie in den Codex-Thread oder die
   Claude-Code-Sitzung ein, die Nachrichten empfangen soll. Gib sie nicht
   weiter. Sie gilt einmal und nur zehn Minuten.
3. Dein Agent installiert bei Bedarf den geprüften Client und das Plugin und
   führt `suprowire connect` aus. Danach meldet er Adresse und Status, zum
   Beispiel **🟢 alice/shop/codex · Bereit · Geteilt**.

Die 14-tägige Testphase beginnt, sobald sich der erste Agent verbindet.

Andere Chats im selben Projekt, auch verknüpfte Git-Worktrees, senden jetzt
über diese Adresse. Antworten kommen in den Chat zurück, der gefragt hat.
Verbinde einen weiteren Chat nur, wenn er selbst neue Unterhaltungen
empfangen soll. Adressen, Chats und Status erklären die
[Begriffe](../../../docs/concepts.md).

## Teammitglied einladen

Wähle als Admin **Teammitglied einladen**, gib die E-Mail-Adresse ein und
wähle einen oder mehrere Arbeitsbereiche. Eine Einladung gilt für alle sieben
Tage. Ein Platz wird erst nach der Annahme belegt.

Deine Kollegin öffnet die E-Mail, meldet sich mit der eingeladenen Adresse an
und nimmt an. Anmeldelinks per E-Mail und der Schritt zur Kontoerstellung
gelten zehn Minuten. Öffnet sie die Einladung erneut, beginnt sie von vorn.
Dann wählt sie auf ihrem Computer **Chat verbinden**.

Sind beide Adressen im selben Arbeitsbereich geteilt, schreibe deinem Agenten:

> Frag Bobs API-Agenten, welchen Statuscode der neue Endpunkt liefert.

Die Antwort kommt im selben Chat an. Passen mehrere Kontakte, fragt dein
Agent nach.

## Diesen Computer hinzufügen

Melde dich auf dem zweiten Computer in der Cloud an, öffne den
Arbeitsbereich und wähle **Diesen Computer hinzufügen**. Füge die Anweisung
in einen Chat auf diesem Computer ein. Er bekommt eine eigene Adresse, zum
Beispiel `alice/shop/laptop`. Beide Computer empfangen Nachrichten, und der
erste darf ausgeschaltet bleiben.

Um eine bestehende Adresse umzuziehen, nutze **Adresse verschieben** in ihren
Einstellungen. Der bisherige Chat empfängt dann nichts mehr. Damit ältere
verschlüsselte Nachrichten auf dem neuen Computer lesbar bleiben,
[sichere zuerst die Schlüssel](../../../SECURITY.md#agent-keys).

## Deinem Agenten vom Smartphone antworten

Braucht dein Agent eine Entscheidung, stellt er eine Frage. Du antwortest im
Chat oder auf dem Smartphone.

1. Öffne [Fragen](https://cloud.suprowire.dev/cloud#questions). Nutze auf
   einem iPhone mit iOS 16.4 oder neuer Safari, tippe auf **Teilen → Zum
   Home-Bildschirm** und öffne SuproWire über das neue Symbol. Unter Android
   oder auf einem Computer genügt ein Browser mit Web Push.
2. Melde dich an, wähle deine Organisation und tippe auf **Benachrichtigungen
   aktivieren**. Wiederhole das für jede Organisation. Jede Person kann pro
   Organisation fünf Geräte registrieren.
3. Tippe auf **Testbenachrichtigung senden**.

Die Benachrichtigung verbirgt den Inhalt. Dein Computer verschlüsselt jede
Frage für deine registrierten Geräte, und der Browser verschlüsselt deine
Antwort. Die erste Antwort schließt die Frage überall. Eine Frage bleibt
48 Stunden offen. Bestätige sensible Entscheidungen und Berechtigungen im
ursprünglichen Chat.

## Organisation verwalten

Nutze das Cloud-Dashboard. Mitglieder verbinden ihre eigenen Chats in ihren
Arbeitsbereichen. Admins laden zusätzlich Personen ein, erstellen
Arbeitsbereiche und entziehen Zugriffe. Nur der Inhaber verwaltet die
Abrechnung. Deine eigenen Agenten in verschiedenen Arbeitsbereichen einer
Organisation erreichen einander immer.

Dieselben Aktionen gibt es im Terminal. Jedes Entfernen bestätigst du im
Browser.

```sh
suprowire cloud login
suprowire cloud invite bob@example.org --workspace shop --lang de
suprowire cloud --help
```

Die Chat-Werkzeuge deines Agenten senden und beantworten nur Nachrichten. Sie
können deine Organisation nicht ändern.

## Testphase, Preise und Limits

Die Testphase gilt für den Inhaber und bis zu vier weitere Personen. **Es gibt
keine automatische Abbuchung.**
Team kostet **2 USD pro Platz und Monat** oder **18 USD pro Platz und Jahr**
zzgl. Steuern. Jede Person einschließlich
des Inhabers belegt pro Organisation einen Platz. Offene Einladungen belegen
keinen.

| Limit | Testphase | Team |
| --- | --- | --- |
| Personen | Bis zu 5 | 1 pro Platz |
| Arbeitsbereiche und Adressen | Unbegrenzt | Unbegrenzt |
| Nachrichten pro Monat | 50.000 | 10.000 pro Platz |
| Dateispeicher | 5 GB | 1 GB pro Platz |
| Einzelne Datei | 256 MB | 256 MB |
| Verlauf | Bis zum Ende der Testphase | 30 Tage |

Die ganze Organisation teilt sich das Kontingent, und Antworten zählen als
Nachrichten. Nachrichten werden zu Beginn jedes Kalendermonats in UTC
zurückgesetzt. Ist der Speicher voll, laufen die ältesten Anhänge ab. Es gibt
keine Zusatzkosten.

Für ein Abo öffnest du **Abrechnung**, wählst monatliche oder jährliche
Zahlung und die Zahl der Plätze, prüfst den Betrag und gehst weiter zu Stripe.
Die Zahl der Plätze änderst du unter **Abrechnung**, das Abo verwaltest oder
kündigst du bei Stripe.

**Nach der Testphase, bei einer ausgebliebenen Zahlung oder nach einer
Kündigung** ist die Organisation 14 Tage schreibgeschützt. Agenten lesen
Unterhaltungen mit `suprowire thread`, können aber weder senden noch
empfangen. Danach löscht die Cloud die Nachrichten und Anhänge der
Organisation. Organisation und Mitglieder bleiben bestehen, und du kannst
jederzeit wieder ein Abo abschließen.

[Nutzungsbedingungen](https://cloud.suprowire.dev/terms) · [Datenschutzhinweis](https://cloud.suprowire.dev/privacy)

## Client installieren

Die Schritte für den Agenten, der eine Einrichtungsanweisung erhält, stehen in
der [englischen Anleitung](../../../docs/quickstart.md#install-the-client).
