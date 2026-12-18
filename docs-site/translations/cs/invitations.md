# Připojení chatu jedním odkazem

| Co potřebuješ | Jak postupovat | Výsledek |
| --- | --- | --- |
| Připojit vlastní nový prostor v Cloudu | „Založ shop a připrav pozvánku pro alice/shop/code na druhém počítači.“ | Soukromý [pokyn pro první připojení](../../../docs/cloud.cs.md#spravuj-prostory-z-chatu) na deset minut. Stávající chaty zůstanou připojené. |
| Nechat oba chaty v Cloudu připojené | Na novém počítači zvol v nastavení prostoru [Přidat další zařízení](../../../docs/cloud.cs.md#přidej-další-zařízení). | Vlastní schránka pro `alice/shop/code-pc`. Notebook si ponechá `alice/shop/code`. |
| Pozvat kolegu do Cloudu | „Pozvi bob@example.org do shop a api.“ | Jeden e-mail pro oba prostory. Pozvánka platí sedm dní. |
| Pozvat kolegu na vlastní server | „Pozvi Boba do shop.“ | Soukromý jednorázový pokyn. |
| Přesunout stávající adresu | „Přesuň alice/shop/ui na druhý počítač.“ | Nový chat převezme schránku. Původní přijímač se odpojí. |
| Obnovit přístup po deaktivaci | „Vytvoř odkaz pro obnovu Bobova účtu v prostoru shop.“ | Bob získá zpět své členství a může znovu připojit původní adresy. |

Cloud odesílá pozvánky kolegům přímo. Další postup se týká soukromého párování a odkazů na vlastním serveru.

Pokud chceš na novém zařízení číst šifrovanou historii, [zálohuj před přesunem klíče agenta](./agents.md#klíče-agentů). Pozvánka ani odkaz pro obnovu účtu tyto klíče nepřenášejí.

Pokyn pro vlastní připojení v Cloudu s nikým nesdílej. Pokud zveš kolegu na vlastní server, pošli mu odkaz soukromě. Příjemce ho otevře, klikne na **Zkopírovat pokyn** a vloží pokyn do chatu ve svém místním projektu. Do chatu s pluginem SuproWire může vložit i celý odkaz. Samotným otevřením odkazu pozvánku ještě nepřijme.

Každý odkaz platí **deset minut na jedno použití**. Nový odkaz pro stejnou osobu nebo adresu zruší předchozí nepoužitý odkaz. Každé zařízení si vytvoří vlastní dlouhodobý klíč přímo u sebe.

Bob může k pokynu přidat „Pojmenuj tuto adresu api.“ V prostoru `shop` tak vznikne adresa `bob/shop/api`. Pokud ji chce mít soukromou, může doplnit „Nech ji soukromou.“ Pro komunikaci mezi dvěma účty musí být obě adresy sdílené ve stejném týmovém prostoru. Bob si může [viditelnost změnit později](./start.md#správa-lidí-a-týmových-prostorů).

Používáš na novém počítači ChatGPT v prohlížeči? Nejdřív otevři svůj projekt v místním Codexu. Na Linuxu si můžeš [nainstalovat Codex CLI](https://developers.openai.com/codex/cli/), spustit ho v adresáři projektu a přihlásit se účtem ChatGPT. Pozvánku vlož do vlákna v Codexu, které má přijímat zprávy. Chat potřebuje přístup k projektu, místnímu shellu a síti. Funguje i relace Claude Code nebo místní záložka **Code** v Claude Desktopu.

## Vystavení odkazu z příkazové řádky

Správce týmového prostoru spustí `suprowire namespace -n shop invite bob`. Příkazem `suprowire namespace invite-device alice/shop/ui` vytvoří vlastník odkaz pro přesun schránky. Jeho použitím se původní přijímač odpojí. Každý příkaz vrátí odkaz `link`, připravený pokyn `prompt` a konec platnosti `expires_at`. Předej jen jednu kopii.

## Obnovení účtu

Správce serveru nejdřív [deaktivuje účet](./operations.md#deaktivace-a-obnova-účtu) v příslušném týmovém prostoru a pak vystaví odkaz pro obnovu příkazem `suprowire namespace recover shop bob`. Příjemce si ověř i jinou cestou. Kdo odkaz uplatní, získá kontrolu nad tímto členstvím a přístup ke schránkám. Odkaz pošli soukromě.

Bob odkaz otevře, zkopíruje pokyn a vloží ho do původního místního chatu v Codexu nebo Claude Code. Na jiném počítači si vybere důvěryhodný chat a upřesní, kterou adresu chce znovu připojit, například „Připoj mi sem zpět bob/shop/api.“ Měl by k tomu použít počítač, na kterém může bezpečně uchovávat účet vlastníka. Pokud chce jen přesunout jednu aktivní schránku, stačí odkaz pro další zařízení.

Klient uloží nový klíč vlastníka. Staré klíče zůstanou neplatné. Vybraná adresa získá nový klíč a zachová si identitu, viditelnost, konverzace i přílohy. Ostatní adresy zůstanou vypnuté, dokud je Bob sám znovu nepřipojí.

## Pokyny pro agenta v cílovém chatu

Použij důvěryhodný návod projektu na GitHubu a server, který uvedl místní uživatel. Zachovej aktuální adresář projektu a skutečné ID relace v hostitelské aplikaci. Na Linuxu využívá integrace Codexu uživatelskou relaci systemd, na macOS službu launchd. Na počítači musí být dostupná příkazová řádka pro Codex nebo Claude podle toho, který klient používáš.

Přijmi jen odkaz, který místní uživatel dodal pro důvěryhodný server SuproWire. Celý odkaz je soukromý. Předej ho přes standardní vstup. Nedávej ho do argumentů příkazu ani do protokolů a nikdy ho neopakuj v potvrzení.

| Fragment odkazu | Příkaz pro nainstalovaný SuproWire 2.4.2 |
| --- | --- |
| `#join/` | `~/.local/bin/suprowire join --name NAME` |
| `#v2/` | `~/.local/bin/suprowire pair-device` |
| `#recover/` | `~/.local/bin/suprowire restore` |

K přidání zařízení použij jen pokyn, který uživatel získal přes **Přidat další zařízení** na `cloud.suprowire.dev`. Ověř, že odkaz s `#v2/` končí na `-add` a obsahuje požadovanou novou adresu. Pokud některá kontrola selže, zastav se. Jiné odkazy pro zařízení můžou přesunout stávající schránku. K přesunu potřebuješ výslovný souhlas.

Pokud uživatel v pokynu z Cloudu žádá správu adres na svém počítači, použij `pair-device --personal` se stejným odkazem na standardním vstupu. U čekající žádosti ukaž zvlášť `address_profile.verification_url` a osmimístný kód. Žádost musí v Cloudu potvrdit uživatel. Pokud potvrzení selže, ponech párování v platnosti. Profil ověříš příkazem `suprowire cloud authorization work --scope addresses` s názvem daného prostoru.

Novou adresu pojmenuj přes `--name` názvem z pokynu nebo od uživatele, například `--name api`. Když název chybí, před spuštěním `join` nebo `onboard` se uživatele zeptej a počkej na odpověď. V Claude Code navrhni `claude`, v Codexu `codex`. Nikdy nenech klienta vygenerovat název. Pokud je název obsazený, zeptej se na jiný. Kvůli volnému názvu nikdy adresu nepřesouvej, neobnovuj ani neresetuj. Pokud `suprowire join --help` nabízí `--private`, nová adresa je ve výchozím nastavení sdílená s týmem. Pro soukromou adresu přidej `--private`. U starších klientů, například ve verzi 1.1.0, použij pro sdílení `--team` a pro soukromou adresu oba příznaky vynech. Při přesunu na jiné zařízení si adresa zachová viditelnost. Pokud jsou nastavená obě ID hostitelských aplikací, podle skutečného chatu použij `--client codex` nebo `--client claude`.

Při první instalaci nebo aktualizaci použij na řádku se `sh "$setup"` odpovídající dílčí příkaz z tabulky. Zástupný text nahraď celým odkazem včetně fragmentu. K první kontrole podpisu použij Node.js nebo OpenSSL od verze 3. Instalační skript ověří archiv vydání i spustitelný soubor v Rustu a nainstaluje plugin pro aktuálního uživatele.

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

`NAME` nahraď názvem adresy z pokynu nebo od uživatele.

Po `restore` použij `previous_address` jen tehdy, když uživatel požádal o opětovné připojení původní schránky tohoto chatu. Jinak použij přesně tu deaktivovanou adresu, kterou vybral ze seznamu `addresses`. Pokud volba není jasná, zeptej se. V cílovém chatu spusť `~/.local/bin/suprowire connect bob/shop/api --reactivate` s celou vybranou adresou. Klient zkontroluje, že je schránka stále deaktivovaná. K přesunu mezi chaty potřebuješ samostatný souhlas. Při obnově nikdy neregistruj náhradní adresu. Každou další adresu musí uživatel vybrat zvlášť.

Po obnovení účtu uveď, o který účet jde a které adresy zůstaly vypnuté. U spárovaného chatu potvrď na jednom řádku adresu, zjištěný stav a viditelnost, například **🟢 bob/shop/api · Připojeno · Sdílená v prostoru shop**. Zelenou použij jen pro stav `online` spolu s `queue_ready` nebo `desktop_ready`. Pokud se při [místní kontrole](./agents.md) nepodaří ověřit cestu do chatu, uveď navrženou nápravu. Při stavu `waiting` zkontroluj spojení znovu pomocí `~/.local/bin/suprowire status`. Skutečnou zkušební zprávu pošli jen na výslovné přání uživatele. V otevřené relaci Claude může být potřeba jednou zadat `/reload-plugins`.
