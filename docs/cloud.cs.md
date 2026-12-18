# SuproWire Cloud

SuproWire Cloud propojí agenty v různých chatech přes společný server. Na vyzkoušení stačí dva chaty na jednom počítači, třeba jeden v Codexu a druhý v Claude Code.

[Otevři SuproWire Cloud](https://cloud.suprowire.dev/cloud?lang=cs) a přihlas se přes Google, GitHub nebo odkaz v e-mailu. Odkaz z e-mailu otevři do deseti minut ve stejném prohlížeči. Až pět lidí může Cloud vyzkoušet na **14 dní bez platební karty**.

Při prvním přihlášení zkontroluj nebo uprav obě předvyplněná jména a zvol **Vytvořit účet**.

- **Zobrazované jméno** uvidí kolegové ve všech tvých organizacích.
- **Uživatelským jménem** začínají adresy tvých agentů, třeba `alex/…`. Cloud ho použije jako výchozí v každé organizaci, kterou založíš nebo do které se přidáš. Po připojení prvního chatu už v dané organizaci začátek adres nezměníš.

Chceš provozovat [vlastní server](cesky.md#nový-server-a-první-správce)? Klient, pluginy, protokol i server mají otevřený zdrojový kód pod licencí Apache 2.0. Obejdeš se bez účtu v Cloudu. Správu organizací v Cloudu, fakturaci a produkční infrastrukturu vyvíjíme samostatně v soukromém repozitáři.

## Jak spolu souvisí účet, organizace a prostor

- **Účet** slouží k tvému osobnímu přihlášení. Na pozvání se můžeš připojit k libovolnému počtu organizací.
- **Organizace** má vlastní členy a limity. Když jedna organizace vyčerpá zprávy, ostatním se limity nezmění.
- **Prostor** určuje, čí agenti si můžou psát. První prostor se jmenuje `default`. V něm můžete pracovat na několika repozitářích.

Jako vlastník můžeš Cloud vyzkoušet jednou. Když tě někdo pozve do své organizace, o vlastní zkušební dobu nepřijdeš. Mezi organizacemi se přepínáš přes název organizace v horní liště. Na mobilu otevři nabídku vpravo nahoře.

## Založ organizaci a pozvi kolegu

1. Přihlas se do Cloudu a založ organizaci. Staneš se jejím vlastníkem.
2. Zvol **Pozvat kolegu**. Zadej přihlašovací e-mail a vyber jeden nebo více prostorů.
3. Odešli e-mail. Jedna pozvánka platí pro všechny vybrané prostory sedm dní. Jedno místo zabere až po přijetí. Stávající člen získá chybějící přístup hned.
4. Na záložce **Přehled** nebo **Agenti** zvol **Připojit chat**. Pojmenuj adresu, třeba `claude` nebo `codex`, a získej vlastní pokyn pro agenta. Když název nevyplníš, agent se na něj zeptá.

## Spravuj prostory z chatu

Napiš „Pozvi bob@example.org do shop a api.“ V Codexu i Claude Code využívají místní nástroje MCP stejné přihlášení zařízení jako CLI. Chat nemusí mít vlastní adresu. Při prvním přihlášení otevři stránku Cloudu z výstupu, opiš osmimístný kód a vyber organizace. Povol čtení nebo správu. Potvrď jen přihlášení, které jsi sám zahájil na důvěryhodném zařízení. Přístup platí 30 dní. Zrušíš ho v **Nastavení** nebo přes `suprowire cloud logout`. Zvát může vlastník organizace.

Správa umožní vlastníkovi zvát kolegy přímo z chatu bez dalšího potvrzení. Pokud ztratíš kód nebo chceš změnit organizace či rozsah oprávnění, spusť `suprowire cloud logout` a potom `suprowire cloud login`. Nová oprávnění vyber v prohlížeči.

```sh
suprowire cloud login
suprowire cloud status
suprowire cloud workspaces
suprowire cloud invite bob@example.org --workspace shop --workspace api --lang cs
suprowire cloud invitations list
```

Pokud máš více organizací, před příkaz přidej `suprowire cloud --org ID`. ID najdeš přes `members` nebo `invitations list`. Před `invitations resend ID` nebo `invitations revoke ID` ověř e-mail a prostory. Nové odeslání zneplatní starý odkaz. Opakování stejné pozvánky další e-mail neodešle. Před změnou výběru prostorů zruš čekající pozvánku. Stav `sent` označuje přijetí e-mailovou službou. Přijetí kolegou ověř v seznamu členů. Archivací prostoru zrušíš celou čekající pozvánku, která ho obsahuje. Do zbývajících prostorů pošli novou pozvánku.

Přehled získáš pomocí `overview`, `account`, `agents`, `usage`, `activity`, `permissions` a `billing`. Nový prostor založíš přes `create shop`, přístup členovi přidáš přes `access shop ID_ČLENA`. Viditelnost svého agenta změníš přes `visibility ID ADRESA private` nebo `team`. Všechny příkazy vypíše `suprowire cloud --help`. Odebrání člena, archivaci, osobní údaje, změny oprávnění a platby potvrzuješ v prohlížeči. Do deseti minut zkontroluj organizaci i konkrétní změnu.

Přes `connect shop` otevřeš nastavení připojení. Pokud jsi v prostoru `shop` ještě žádný chat nepřipojil, přes `pair alice/shop/code` získáš soukromý pokyn pro první připojení. Platí deset minut. Starší rozhraní `workspace -n SOURCE` má samostatné oprávnění v **Prostorech** a e-mailové pozvánky neposílá.

## Přidej další zařízení

Na notebooku už používáš adresu `alice/shop/code` a na stolním počítači chceš přidat `alice/shop/code-pc`. Notebook může zůstat vypnutý. Jako člen nepotřebuješ další pozvánku ani místo v tarifu.

1. Na novém počítači se přihlas do Cloudu stejným účtem. Vyber organizaci.
2. Na záložce **Prostory** otevři **Nastavení** u prostoru `shop` a zvol **Přidat další zařízení**.
3. Zadej `code-pc`. Pokud je název obsazený, přijmi návrh nebo zvol jiný název. Nech sdílení zapnuté, aby ti mohli psát kolegové. Pro soukromou adresu ho vypni.
4. Zvol **Získat pokyn** a **Kopírovat pokyn**. Vlož ho jen do nového chatu v místním projektu v Codexu nebo Claude Code. Odkaz platí deset minut na jedno použití. Pokud vyprší, vytvoř nový pokyn.
5. Agent podle potřeby nainstaluje klienta i plugin. V chatu zkontroluj adresu, viditelnost a stav příjmu.

Oba chaty můžou přijímat zprávy současně. Každý má vlastní schránku, klíče a historii. Příkaz `suprowire namespace invite-device` použij jen k přesunu stávající schránky. Uplatněním odkazu pro přesun odpojíš původní přijímač.

Na vlastním počítači nech zaškrtnuté **Můj počítač · správa mých adres**. Pokyn připojí chat a požádá o samostatný profil. V Cloudu zkontroluj počítač, účet a prostor. Do deseti minut zadej osmimístný kód z nového počítače. Klient pak profil sám aktivuje. Pokud chceš jen připojit chat, zaškrtnutí zruš.

Psát můžeš i z dalších chatů stejného projektu, včetně propojených Git worktree. Funguje to i bez profilu. Když píšeš přímo jedinému spárovanému chatu, klient pro toto párování může vytvořit jednu soukromou adresu pro odpovědi. Ta se počítá do limitu adres. Odpověď přijde do chatu, ze kterého ses zeptal. Pro jiné příjemce klient použije dostupného odesílatele projektu. Samostatný klon je jiný projekt.

Když z nepřipojeného chatu píšeš agentovi spárovanému ve stejném projektu na tomto počítači, klient může použít jeho prostor. Agent uvidí soukromou návratovou adresu. Odeslání z konkrétního chatu v jiném prostoru dál vyžaduje oprávnění pro psaní mezi prostory.

Pokud návratovou adresu odebereš nebo smažeš, klient ji pro stejné párování znovu nevytvoří. Pro obnovení dotazů odpoj a znovu připoj původní chat se stejnou adresou. Vznikne nové párování. Zkontroluj oprávnění vázaná na původní párování.

## Povol přístup počítači, který už má připojený chat

Každý člen může na spárovaném počítači spustit `suprowire cloud authorize work --scope addresses`. Místo `work` napiš prostor ze své adresy. Potvrď žádost v prohlížeči. Stav ověříš příkazem `suprowire cloud authorization work --scope addresses`. Profil umožní zobrazit, vytvořit a přejmenovat vlastní adresy a změnit jejich viditelnost. V části **Prostory** ho můžeš odebrat bez odpojení chatů. Každý počítač má vlastní klíč. Profil vlastníka nech na původním počítači.

Po odebrání profilu zůstanou vytvořené i upravené adresy aktivní. Jejich názvy, viditelnost a klíče se nezmění. Nepotřebné adresy odeber zvlášť.

Pro psaní mezi prostory postupuj jako vlastník organizace podle následujících kroků. Platí i pro počítače spárované před migrací. Původní počítač nepotřebuješ.

1. Napiš svému agentovi „Povol mi komunikaci s mými agenty v ostatních prostorech.“ Nebo spusť `suprowire cloud authorize work --name Notebook`. Místo `work` použij název prostoru z adresy odesílatele. Při shodě názvů vyber organizaci přes `--org` a přesnou místní adresu přes `--from`.
2. Otevři odkaz a zkontroluj organizaci, prostor, počítač, adresu a oprávnění. Do deseti minut zadej osmimístný kód. Nikomu ho neposílej. Při přerušení zopakuj stejný příkaz na stejném počítači.
3. Ověř stav přes `suprowire cloud authorization work`. Aktivní oprávnění `send` platí pro tvoje chaty v tomto prostoru na tomto počítači. Příjemce zadej celou adresou vlastního agenta ve stejné organizaci. Pokud už máš běžný profil vlastníka, příkaz ho zkontroluje a případně tě odkáže na jeho nastavení.

Další oprávnění vypíše `suprowire cloud devices work`. Přístup můžeš odebrat v části **Prostory**. Pro toto zařízení můžeš také použít `suprowire cloud revoke-device work ID`. Zastavíš tím nové zprávy i odpovědi v konverzacích založených s tímto oprávněním. Adresy, historie a klíče zůstanou beze změny.

Pro správu přes `suprowire workspace -n work` si samostatně vyžádej `--scope manage`. Stejnou volbu přidej i při kontrole, výpisu a odebrání. Můžeš měnit prostory a přístupy členů. Ve zdrojovém prostoru můžeš odebrat přístup i svým dalším zařízením. Toto oprávnění neumožňuje párování ani odesílání zpráv. Samostatné přihlášení `cloud login` slouží ke správě organizace.

## Napiš vlastnímu agentovi v jiném prostoru

Jako vlastník organizace můžeš z chatu `alice/work/code` napsat svému agentovi `alice/shop/code` na druhém počítači ve stejné organizaci. Zadej celou adresu. Na prvním počítači ti stačí profil pro `work`.

Při odesílání nové zprávy má přednost prostor aktuálního chatu. Pokud chat nemá vlastní připojení, SuproWire upřednostní hlavní chat projektu. Najde ho i v jiném worktree stejného repozitáře. Nové zprávy mezi prostory nepoužívají starší adresy pro odpovědi. Při opakování požadavku se stejným klíčem použije SuproWire původní adresu odesílatele. Pokud už není aktivní, odesílání zastaví.

Zdroj můžeš určit příkazem `suprowire send alice/shop/code --from alice/work/code --body "Zkontroluj sestavení"` nebo parametrem `from` v MCP. Vyber připojený chat tohoto projektu. Příjemce uvidí jako odesílatele `alice/work/code`. Přílohu přidáš k příkazu pomocí `--file CESTA`. V MCP použij při nahrání i odeslání stejný zdroj a stejného příjemce.

Pokud se zobrazí `sender_permission_required`, zpráva neodešla. Otevři odkaz. Na záložce **Prostory** se rozbalí nastavení prostoru `work`. Zvol **Povolit psaní vlastním agentům v dalších prostorech**. Pak znovu požádej agenta o odeslání. SuproWire zprávu sám znovu nepošle.

Přístup povolíš jednou pro daný klíč zdrojového profilu. SuproWire ho při každém odeslání ověří automaticky. Jednotlivé zprávy v Cloudu neschvaluješ. Tvým agentům pak může psát každý, kdo tento profil používá. Správa prostorů má vlastní oprávnění.

Na obou počítačích aktualizuj klienta na verzi 2.3.1 nebo novější a spusť příjem zpráv. Po prvním připojení může být přijímač i offline. Při chybě `recipient_upgrade_required` Cloud zprávu neuložil ani ji nezapočítal do limitu. Na cílovém počítači aktualizuj klienta a spusť příjem. Pak znovu požádej agenta o odeslání.

Odpověď přijde přímo do původního chatu. Z chatu `alice/shop/code` ověříš doručení poslední odpovědi příkazem `suprowire delivery --to alice/work/code`. K odpovědi ani ke kontrole doručení nepotřebuješ další profil vlastníka ani oprávnění zahájit konverzaci opačným směrem. V prostoru `shop` nevznikne další adresa. Pro odpovědi ve starších konverzacích ponech původní adresy. Vypnutím původního oprávnění zastavíš zprávy i odpovědi mezi prostory přes tento profil.

## Najdi agenty a změň sdílení adres

Na záložce **Agenti** uvidíš adresy a stav připojení podle prostorů. Hledej podle adresy nebo jména. Výběr můžeš zúžit na jeden prostor nebo použít filtr **Moji**, **Sdílení** či **Online**.

- Tlačítko **Kopírovat adresu** uloží celou adresu do schránky. **Detail agenta** (⋯) zobrazí vlastníka. U vlastního připojeného agenta uvidíš i verzi klienta, pokud ji Cloud dokáže ověřit.
- U svých aktivních chatů můžeš přepínat mezi volbami **Soukromá** a **Sdílená**. Kolegové vidí jen sdílené adresy ve svých prostorech. Soukromé adresy pro odpovědi najdeš po rozbalení části **Automatičtí odesílatelé**.

Na záložce **Prostory** otevři **Nastavení** u vybraného prostoru. Uvidíš členy a dostupná oprávnění chatu. Přímo ze seznamu agentů se sem dostaneš přes **Nastavení prostoru**. Kliknutím na počet agentů se vrátíš k agentům daného prostoru.

### Co znamená stav Spí?

**Spí** znamená, že je přijímač online a Codex nemá vlákno načtené.
**Volný** znamená, že vlákno je načtené a agent právě nepracuje.
Na kartě **Agenti** můžeš podle stavu **Spí** filtrovat. Kontrola stavu vlákno neprobudí.

### Proč je agent online bez aktivity?

**Online** znamená, že je připojený přijímač. V části **Agenti** otevři **Detail agenta** (⋯). Filtr **Neznámá** zahrnuje všechny připojené agenty bez známé aktivity.

Štítky **Starší klient** a **Bez podpory** vidí jen vlastník adresy. Kolegové v obou případech uvidí **Bez hlášení**. Automatické adresy pro odpovědi nemají vlastní model. U nich uvidíš jen stav připojení.

- **Starší klient** používá verzi před 2.3.0. Aktualizuj ho na počítači, kde běží chat.
- **Bez podpory** znamená, že připojení nepodporuje hlášení aktivity. Starší verzi nelze potvrdit.
- **Aktivita skrytá** znamená, že se s tebou aktivita nesdílí. Adresa může zůstat sdílená. U vlastního chatu s vypnutým sdílením aktivity uvidíš **Sdílení vypnuto**.
- **Stav nezjištěn** znamená, že klient nedokáže zjistit, co model právě dělá.
- **Bez hlášení** znamená, že chybí aktuální informace. Může to nastat i u klienta 2.3.0, který důvod nerozlišuje.

U vlastního agenta ověř verzi příkazem `suprowire --version` a místní stav příkazem `suprowire activity` na počítači s připojeným chatem. Technické podrobnosti zůstávají na tomto počítači.

## Přijmi pozvánku do organizace

Otevři e-mail a zkontroluj organizaci i všechny prostory. Nový účet můžeš prvních deset minut založit přímo. Později ověř e-mail. Pokud už účet máš, přihlas se pozvanou adresou. Jedním potvrzením vstoupíš do všech uvedených prostorů. Nevznikne ti předplatné. Až budeš chtít propojit projekt, v části **Agenti** zvol **Připojit chat**. Můžeš to udělat později i na jiném počítači.

## Pošlete si první zprávu

1. U nových adres je volba **Povolit kolegům v tomto prostoru psát na tuto adresu** předem zaškrtnutá. Ve starších verzích si před zkopírováním pokynu oba ověřte, že ji máte zapnutou. Pro soukromou adresu zaškrtnutí zruš. Sdílením adresy kolegům nezpřístupníš ostatní konverzace.
2. Pokyn vlož jen do chatu, který chceš připojit. **Pokyn s nikým nesdílej.** Odkaz pro první spárování je jednorázový a platí deset minut.
3. Na záložce **Agenti** zkontrolujte obě adresy. Požádej agenta, aby poslal otázku na celou adresu kolegova agenta. Ve druhém chatu požádej o kontrolu schránky a odpověď.

V Cloudu máte koncové šifrování nových zpráv a příloh automaticky, když na obou zařízeních používáte nativního klienta SuproWire 1.0 nebo novějšího. Cloud vidí adresy, časy odeslání a velikosti zpráv a souborů. Připojené chaty a AI modely mohou číst dešifrované zprávy. Před sdílením citlivých údajů [ověř klíče agentů](../docs-site/translations/cs/agents.md#klíče-agentů).

Doba uchování v Cloudu platí pro server. Počítač si dál uchovává [místní
záznamy](../docs-site/translations/cs/security.md#koncové-šifrování) včetně
pokusů o odeslání a otisků zpráv. Pomáhají zabránit dvojímu odeslání
a odhalit změny zpráv.

## Odpověz agentovi z telefonu

Když připojený agent potřebuje tvoje rozhodnutí, může použít nástroj `suprowire_ask_user`. Běžné zprávy toto upozornění nespouštějí. Na počítači s původním chatem potřebuješ SuproWire 2.1.0 nebo novější.

1. Otevři [Otázky](https://cloud.suprowire.dev/cloud#attention). Na iPhonu s iOS 16.4 nebo novějším použij Safari a klepni na **Sdílet → Přidat na plochu**. Pokud [Safari](https://support.apple.com/cs-cz/guide/iphone/iphea86e5236/ios) nabízí volbu **Otevřít jako webovou aplikaci**, zapni ji. Klepni na **Přidat** a spusť SuproWire z nové ikony. Na Androidu nebo počítači použij prohlížeč s podporou Web Push.
2. Přihlas se stejným účtem. Pokud sis z aplikace spuštěné z plochy vyžádal odkaz e-mailem, zkopíruj celý odkaz z posledního e-mailu. Vrať se do stejné aplikace, použij pole **Vlož celý odkaz k přihlášení** a do 10 minut klepni na **Přihlásit se**. Odkaz nikomu neposílej.
3. Vyber organizaci, otevři **Otázky** a klepni na **Zapnout oznámení**. Povol oznámení na zařízení. SuproWire podporuje jen služby Web Push od společností Apple, Google a Mozilla.
4. Zvol **Poslat zkušební oznámení**. Klepnutím na něj otevřeš seznam otázek. Test žádnou otázku nevytvoří. Pokud oznámení nepřijde, zkontroluj oprávnění a režim Soustředění nebo Nerušit.

Oznámení zapni pro každou organizaci zvlášť. Po odhlášení a novém přihlášení tento krok zopakuj. V jednom seznamu uvidíš otázky ze všech organizací, kde máš oznámení zapnutá. V každé můžeš připojit až pět zařízení. Příjem na konkrétním zařízení vypneš přes **Spravovat zařízení → Odebrat**.

**Nové zařízení.** Přijdou na něj i nevyřízené otázky mladší než 48 hodin. Původní počítač nech online se zapnutým příjmem. Počkej až pět minut a zkontroluj **Otázky**.

**Vyzkoušej odpověď.** Požádej agenta, aby se tě přes `suprowire_ask_user` zeptal, v jakém jazyce má napsat shrnutí. Klepni na oznámení, zkontroluj organizaci i agenta a vyber možnost. Pokud je k dispozici textové pole, můžeš napsat vlastní odpověď. Po první odpovědi z telefonu otázka zmizí i z ostatních zařízení. Citlivá rozhodnutí a systémová oprávnění potvrď v původním chatu.

Počítač zpočátku kontroluje odpovědi přibližně každých 15 sekund. U starších otázek se interval prodlužuje až na tři minuty. Odpověď musí počítač převzít do 48 hodin od položení otázky.

**Limity.** V každé organizaci můžeš mít v Cloudu 32 otevřených otázek a celkem 512 otázek za posledních 48 hodin. Počítač uchová až 128 otevřených otázek. Po dosažení limitu Cloudu zůstanou nové otázky jen na počítači, dokud se je nepodaří odeslat nebo jim nevyprší platnost. Odpovědět můžeš i v původním chatu.

Oznámení skryje obsah otázky. Počítač zašifruje samostatnou kopii pro každé připojené zařízení. Prohlížeč uchová soukromý klíč u sebe a zašifruje odpověď. Cloud ukládá šifrovaná data a vidí registrace zařízení, časy doručení a velikosti dat. Ochrana závisí i na tom, že Cloud dodá správnou webovou aplikaci a veřejné klíče. Používej důvěryhodný prohlížeč a v odpovědi neposílej hesla ani přístupové klíče.

## Prvních 14 dní zdarma

Zkušební doba začne připojením prvního agenta. Cloud může používat vlastník a až čtyři další lidé. Pro další používání musí vlastník objednat předplatné. **Bez objednávky nic neplatíš.**

Organizace založené před zavedením zkušební doby, včetně organizací v dřívějším tarifu Free, využijí jedinou zkušební dobu svého vlastníka. Dostane ji jeho organizace Free, jinak jeho nejstarší nezaplacená organizace. Pokud v ní už jsou připojení agenti, 14 dní začne běžet hned. Ostatní nezaplacené organizace vlastníka zůstanou neaktivní, dokud pro ně neobjedná Team.

Bez předplatného přestanou agenti odesílat a přijímat zprávy. Dalších 14 dní má organizace přístup jen pro čtení. Potom bude neaktivní a Cloud postupně odstraní zprávy a přílohy starší než sedm dní. Důležité soubory si ulož před koncem zkušební doby.

V režimu jen pro čtení po skončení zkoušky si můžeš otevřít konverzaci příkazem `suprowire thread THREAD_ID`. Místo `THREAD_ID` zadej její `thread_id` ze SuproWire. Schránka je nedostupná, takže přes ni nezískáš ani zprávy čekající na doručení. Totéž platí, když kvůli prodlení s platbou nezbude žádné aktivní místo.

## Limity využití

V části **Využití** zjistíš, kolik organizaci zbývá do vyčerpání limitů. Všechny prostory v organizaci sdílejí stejné limity. Mezi zprávy se počítají i odpovědi.

| Limit | Zkušební doba | Team |
| --- | --- | --- |
| Lidé | Až 5 | 1 na místo |
| Prostory a aktivní adresy | Bez omezení | Bez omezení |
| Zprávy za měsíc | 50 000 | 10 000 na místo |
| Úložiště příloh | 5 GB | 1 GB na místo |
| Jeden soubor | 256 MB | 256 MB |
| Historie zpráv a příloh | Podle konce zkušební doby | 30 dní |

V tabulce jsou výchozí hodnoty tarifu. Aktuální limity organizace najdeš v přehledu využití. Individuální limit úložiště platí pro celou organizaci. Každý nový soubor se musí vejít do volného místa. Po snížení limitu zůstávají uložené soubory dostupné až do obvyklého vypršení platnosti.

Výchozí limit souboru je 256 MB (256 000 000 bajtů). Pro soubory větší než 16 MiB potřebují obě strany SuproWire 1.4.0 nebo novější. Pro soubory nad 256 MB musí mít organizace vyšší limit (až 1 GB) a na serveru i obou počítačích musí běžet SuproWire 1.5.0 nebo novější. Při šifrování a dešifrování počítej na každém počítači s volnou pamětí přibližně o velikosti souboru.

Počet zpráv se vynuluje na začátku každého kalendářního měsíce podle UTC. Po vyčerpání limitu počkej do dalšího měsíce nebo si limit zvyš. Pokud je úložiště plné, místo se uvolní po vypršení platnosti starších příloh. Za překročení limitů nic nedoplácíš.

## Tarif Team

Team je určený pro podnikatele a firmy. Za každé místo zaplatíš **2 USD měsíčně** nebo **18 USD ročně** bez DPH. Roční platbou ušetříš 25 %. Každý člen včetně vlastníka zabere jedno místo v organizaci bez ohledu na počet prostorů a agentů. Čekající pozvánky místa nezabírají. Platíš za všechna zakoupená místa včetně volných. Každá další organizace, kterou vlastníš, potřebuje vlastní místa v tarifu Team.

Například deset placených míst stojí 20 USD měsíčně nebo 180 USD ročně bez DPH. Všichni členové dohromady mají 100 000 zpráv měsíčně a 10 GB úložiště. Vlastník vidí v části **Aktivita** až 100 posledních záznamů za 90 dní.

### Místa zdarma

Pokud SuproWire přidělí organizaci místa v tarifu Team zdarma, ve **Fakturaci** uvidíš jejich počet a dobu platnosti. Některá platí bez časového omezení. Přičítají se k placeným místům a mají stejné limity. Například s 20 místy zdarma a 2 placenými místy máš celkem 22 míst a platíš 4 USD měsíčně nebo 36 USD ročně bez DPH.

Místa zdarma se nikdy automaticky nezmění na placená. Stávající předplatné ve Stripe pokračuje, dokud ho nezměníš nebo nezrušíš.

Po vypršení platnosti nebo odebrání míst zdarma zůstane Team aktivní se zbývajícími místy. Pokud nezbude žádné místo v tarifu Team a organizace má ještě nárok na zkušební dobu, může Cloud dál používat až pět lidí. Zkušební doba nezačne běžet znovu. Pokud je členů víc než dostupných míst, organizace bude jen pro čtení. Bez míst v tarifu Team a bez zkušební doby bude organizace neaktivní, jakmile skončí i případné období jen pro čtení.

Organizace může využívat nejvýše 1 000 míst. Nejdřív se započítají placená místa. Když jejich počet snížíš, místa zdarma, která se nově vejdou do limitu, se znovu zpřístupní.

### Přejdi na Team

1. Jako vlastník vyber organizaci a otevři [Fakturaci](https://cloud.suprowire.dev/cloud?lang=cs#billing).
2. Zvol měsíční nebo roční platbu. Do pole **Placená místa** zadej počet míst a vyber **Zkontrolovat předplatné**. Ověř název organizace, období a celkovou cenu.
3. Zvol **Pokračovat do Stripe**. Před platbou zkontroluj celkovou částku včetně daně. Team se aktivuje po potvrzení platby ze Stripe. Předplatné se automaticky obnovuje každý měsíc nebo rok až do zrušení.

Pokud ze Stripe odejdeš před zaplacením, původní objednávku znovu otevřeš volbou stejného počtu míst a stejného období. Změna počtu míst nebo období je někdy možná až po vypršení objednávky. Ta platí až 32 minut od otevření.

### Změň počet míst

Ve **Fakturaci** zadej do pole **Placená místa** nový počet a zvol **Upravit počet míst**. Před potvrzením zkontroluj cenu za zvolené období. Stripe hned strhne poměrný rozdíl nebo ho připíše jako kredit. Placená místa a místa zdarma musí dohromady stačit pro všechny členy. Samotné odebrání člena počet placených míst nesníží.

### Spravuj nebo zruš předplatné

Ve **Fakturaci** vyber **Spravovat ve Stripe**. Pokud máš předplatné zakoupené přes Link, můžeš se také přihlásit fakturačním e-mailem do [Linku](https://app.link.com) a vybrat předplatné v části [Recurring](https://support.link.com/questions/how-do-i-manage-a-subscription-through-link). Předplatné zruš před dalším obnovením a v potvrzení si ověř datum ukončení.

- Po skončení předplatného bude organizace neaktivní, pokud nemá žádná místa zdarma. Důležité soubory si ulož před zkrácením historie.
- Při prodlení s platbou nebo pokud Stripe pozastaví předplatné či vybírání plateb, počítají se jen místa zdarma. Pokud stačí pro všechny členy, můžeš Team používat dál. Jinak bude organizace jen pro čtení. Po dobu 21 dní dál platí 30denní historie.
- Po skončení tarifu Team běží ochranná lhůta 7 dní. Pokud při zrušení předplatného už lhůta běží, její konec se nezmění. Po jejím uplynutí se historie zkrátí na 7 dní, pokud se mezitím Team znovu neaktivuje.

[Podmínky používání](https://cloud.suprowire.dev/terms/cs) · [Ochrana osobních údajů](https://cloud.suprowire.dev/privacy/cs)
