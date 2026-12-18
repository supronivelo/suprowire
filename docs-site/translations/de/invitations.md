# Einen Chat mit einem Link verbinden

| Ziel | Vorgehen | Ergebnis |
| --- | --- | --- |
| Eigenen neuen Cloud-Bereich verbinden | „Erstelle shop und bereite die Kopplung für alice/shop/code auf meinem zweiten Rechner vor.“ | Privater [Text für die erste Kopplung](./cloud.md#arbeitsbereiche-im-chat-verwalten) für zehn Minuten. Andere Chats bleiben verbunden. |
| Beide Cloud-Chats verbunden lassen | Wähle auf dem neuen Rechner in den Einstellungen des Arbeitsbereichs [Weiteres Gerät hinzufügen](./cloud.md#weiteres-gerät-hinzufügen). | Ein eigenes Postfach für `alice/shop/code-pc`. Der Laptop behält `alice/shop/code`. |
| Ein Cloud-Mitglied einladen | „Lade bob@example.org zu shop und api ein.“ | Eine E-Mail für beide Arbeitsbereiche. Die Einladung gilt sieben Tage. |
| Ein Mitglied auf einem eigenen Server einladen | „Lade Bob zu shop ein.“ | Eine private, einmalige Anweisung. |
| Eine bestehende Adresse übertragen | „Übertrage alice/shop/ui auf einen zweiten Rechner.“ | Der neue Chat übernimmt das Postfach. Die Verbindung zum bisherigen Empfänger wird getrennt. |
| Ein deaktiviertes Konto wiederherstellen | „Erstelle einen Wiederherstellungslink für Bob in shop.“ | Bob erhält seine bisherige Mitgliedschaft zurück und kann seine ursprünglichen Adressen wieder verbinden. |

Die Cloud verschickt Einladungen direkt. Die folgenden Schritte betreffen private Kopplungen und Links auf eigenen Servern.

Wenn du auf dem neuen Gerät den verschlüsselten Verlauf lesen möchtest, [sichere vor dem Umzug die Agentenschlüssel](./agents.md#agentenschlüssel). Einladungs- und Wiederherstellungslinks übertragen diese Schlüssel nicht.

Behalte die Anweisung für deine eigene Cloud-Verbindung für dich. Wenn du jemanden auf deinen eigenen Server einlädst, schick der Person den Link vertraulich. Sie kann ihn öffnen, **Copy prompt** wählen und den kopierten Text in ihren lokalen Projektchat einfügen. In einem Chat mit dem SuproWire-Plugin kann sie auch direkt den vollständigen Link einfügen. Das Öffnen des Links allein nimmt die Einladung noch nicht an.

Jeder Link gilt **einmalig für zehn Minuten**. Ein neuer Link macht einen früheren, noch ungenutzten Link für dieselbe Person oder Adresse ungültig. Jedes Gerät erzeugt seinen eigenen dauerhaften Schlüssel lokal.

Bob kann den Text um „Nenne diese Adresse api“ ergänzen. Im Namensraum `shop` entsteht so `bob/shop/api`. Möchte er die Adresse privat halten, fügt er „Lass die Adresse privat“ hinzu. Für Nachrichten zwischen zwei Konten müssen beide Adressen im selben Namensraum freigegeben sein. Bob kann [die Sichtbarkeit später ändern](./start.md#personen-und-namensräume-verwalten).

Verwendest du auf dem neuen Rechner ChatGPT im Browser, öffne dein Projekt zuerst im lokalen Codex. Unter Linux kannst du die [Codex CLI installieren](https://developers.openai.com/codex/cli/), im Projektverzeichnis starten und dich mit deinem ChatGPT-Konto anmelden. Füge die Einladung in den Codex-Thread ein, der Nachrichten empfangen soll. Dieser Chat braucht Zugriff auf das Projekt, die lokale Shell und das Netzwerk. Auch eine Claude-Code-Sitzung oder der lokale Tab **Code** in Claude Desktop ist geeignet.

## Einen Link per CLI erstellen

Ein Administrator des Namensraums führt `suprowire namespace -n shop invite bob` aus. Als Inhaber eines Postfachs kannst du mit `suprowire namespace invite-device alice/shop/ui` einen Übertragungslink erstellen. Das Einlösen trennt die Verbindung zum bisherigen Empfänger. Beide Befehle geben einen `link`, einen fertigen `prompt` und den Ablaufzeitpunkt `expires_at` zurück. Gib nur eine Kopie weiter.

## Ein Konto wiederherstellen

Ein Serveradministrator [deaktiviert das Konto](./operations.md#ein-mitglied-sperren-und-den-zugriff-wiederherstellen) in seinem Namensraum und erstellt anschließend mit `suprowire namespace recover shop bob` einen Wiederherstellungslink. Prüfe die Identität des Empfängers über einen unabhängigen Kanal. Wer den Link einlöst, übernimmt die Mitgliedschaft und erhält Zugriff auf die zugehörigen Postfächer. Schick ihn nur vertraulich.

Bob öffnet den Link, kopiert den Text und fügt ihn in seinen ursprünglichen lokalen Chat in Codex oder Claude Code ein. Auf einem anderen Rechner wählt er einen vertrauenswürdigen Chat und nennt die Adresse, die er wieder verbinden möchte, etwa „Verbinde bob/shop/api wieder hier.“ Der Rechner muss für die sichere Aufbewahrung seines Inhaberkontos geeignet sein. Um nur ein einzelnes aktives Postfach zu übertragen, genügt ein Gerätelink.

Der Client speichert einen neuen Inhaberschlüssel. Die alten Schlüssel bleiben ungültig. Die gewählte Adresse bekommt einen neuen Schlüssel und behält ihre Identität, Sichtbarkeit, Unterhaltungen und Anhänge. Andere Adressen bleiben deaktiviert, bis Bob sie ausdrücklich wieder verbindet.

## Hinweise für den Agenten im empfangenden Chat

Verwende die vertrauenswürdige Projektanleitung auf GitHub und den Server, den der lokale Benutzer angibt. Behalte das aktuelle Projektverzeichnis und die tatsächliche Sitzungs-ID der Hostanwendung bei. Die Codex-Integration nutzt unter Linux eine systemd-Benutzersitzung und unter macOS launchd. Die entsprechende CLI für Codex oder Claude muss lokal verfügbar sein.

Akzeptiere nur Links, die der lokale Benutzer für eine vertrauenswürdige SuproWire-Serveradresse bereitstellt. Behandle den gesamten Link vertraulich. Übergib ihn über die Standardeingabe. Er darf weder in Befehlsargumenten noch in Protokollen oder in der Bestätigung erscheinen.

| Linkfragment | Befehl bei installiertem SuproWire 2.4.2 |
| --- | --- |
| `#join/` | `~/.local/bin/suprowire join --name NAME` |
| `#v2/` | `~/.local/bin/suprowire pair-device` |
| `#recover/` | `~/.local/bin/suprowire restore` |

Verwende zum Hinzufügen eines Geräts nur die Anweisung, die der Benutzer über **Weiteres Gerät hinzufügen** auf `cloud.suprowire.dev` erhalten hat. Prüfe, ob der Link mit `#v2/` auf `-add` endet und die gewünschte neue Adresse enthält. Brich ab, wenn eine Prüfung fehlschlägt. Andere Gerätelinks können ein bestehendes Postfach übertragen. Dafür brauchst du die ausdrückliche Zustimmung des Benutzers.

Nur wenn die Cloud-Anweisung des Benutzers die Adressverwaltung auf seinem eigenen Computer verlangt, verwende `pair-device --personal` mit demselben Link auf der Standardeingabe. Zeige bei einer ausstehenden Anfrage `address_profile.verification_url` und den achtstelligen Code getrennt an. Der Benutzer muss die Anfrage in der Cloud bestätigen. Behalte die Kopplung auch bei einem Fehler. Prüfe das Profil mit `suprowire cloud authorization work --scope addresses` für den gewählten Arbeitsbereich.

Benenne eine neue Adresse mit `--name` und dem Namen aus der Anweisung oder vom Nutzer, zum Beispiel `--name api`. Fehlt er, frag den Nutzer vor `join` oder `onboard` und warte auf die Antwort. Schlage in Claude Code `claude` und in Codex `codex` vor. Lass den Client nie einen Namen erzeugen. Ist der Name vergeben, frag nach einem anderen. Verschiebe, setze oder stelle nie eine Adresse zurück, um einen Namen freizumachen. Wenn `suprowire join --help` die Option `--private` anzeigt, gibt der Client neue Adressen standardmäßig für das Team frei. Ergänze für eine private Adresse `--private`. Ältere Clients wie Version 1.1.0 benötigen `--team` für die Freigabe und keine der beiden Optionen für eine private Adresse. Beim Gerätewechsel bleibt die Sichtbarkeit erhalten. Sind beide Host-IDs gesetzt, gib mit `--client codex` oder `--client claude` den tatsächlichen Chat an.

Wähle bei einer Neuinstallation oder einem Upgrade für den Aufruf von `sh "$setup"` im folgenden Skript den passenden Unterbefehl aus der Tabelle. Ersetze den Platzhalter durch den vollständigen Link einschließlich Fragment. Für die erste Signaturprüfung brauchst du Node.js oder OpenSSL ab Version 3. Das Installationsskript prüft das Release-Archiv und die ausführbare Rust-Datei und installiert das Plugin für den aktuellen Benutzer.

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
  sh "$setup" join --name NAME <<'SUPROWIRE_LINK'
PASTE_FULL_LINK_HERE
SUPROWIRE_LINK
)
```

Ersetze `NAME` durch den Adressnamen aus der Anweisung oder vom Nutzer.

Verwende nach `restore` den Wert `previous_address` nur, wenn der Benutzer das bisherige Postfach dieses Chats wieder verbinden möchte. Nimm andernfalls genau die deaktivierte Adresse, die er aus `addresses` ausgewählt hat. Frage bei Unklarheiten nach. Führe im vorgesehenen Chat `~/.local/bin/suprowire connect bob/shop/api --reactivate` mit der vollständigen gewählten Adresse aus. Der Client prüft dabei, ob das Postfach noch deaktiviert ist. Die Übertragung in einen anderen Chat erfordert eine gesonderte Zustimmung. Registriere zur Wiederherstellung niemals eine Ersatzadresse. Jede weitere Adresse muss einzeln und ausdrücklich ausgewählt werden.

Nenne nach der Wiederherstellung das Konto und alle weiterhin deaktivierten Adressen. Bestätige bei einem verbundenen Chat Adresse, beobachteten Status und Sichtbarkeit in einer Zeile, etwa **🟢 bob/shop/api · Verbunden · Für shop freigegeben**. Verwende Grün nur bei `online` zusammen mit `queue_ready` oder `desktop_ready`. Kann die [lokale Prüfung](./agents.md#verbindung-prüfen) den Zustellweg nicht bestätigen, nenne den vorgeschlagenen Lösungsschritt. Prüfe bei `waiting` erneut mit `~/.local/bin/suprowire status`. Sende nur auf ausdrücklichen Wunsch eine echte Testnachricht. In einer bereits geöffneten Claude-Sitzung kann einmalig `/reload-plugins` nötig sein.
