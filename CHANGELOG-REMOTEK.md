# Changelog Remotek (client)

Formato: Keep a Changelog 1.1.0, in italiano. Versioni: `remotek-<upstream>-<n>`.
Una riga per cambiamento visibile a chi usa o installa il client; la sezione
"Sicurezza" e' obbligatoria per ogni correzione di sicurezza.
Gli sha `hbb_common` fra parentesi, in ogni versione, sono il commit del
submodule che l'eseguibile di quella versione porta con se', non quello che
introdusse il singolo cambiamento. `verifica-patch.sh` sez. 13 tiene quelli di
"Non rilasciato" allineati al gitlink di `libs/hbb_common`; le versioni
rilasciate non si riscrivono.

## [Non rilasciato]

### Aggiunto
- Build del client per macOS (Apple Silicon da macOS 12.3, Intel da 10.14) come `Remotek.app` in un DMG. Non ancora distribuito: mancano firma Developer ID, notarizzazione e collaudo su un Mac vero.
- Build del client per Android (arm64): dal telefono si comanda un PC e da un PC si comanda il telefono, dopo il tocco su Accetta. Verso il telefono funzionano anche `remotek-cli terminal` ed `exec`, senza installare altro: la shell e' quella di Android e gira coi permessi dell'app Remotek, non da amministratore; il cliente vede lo script prima di accettare e l'output in diretta. L'app si apre con l'impronta o il PIN del telefono e non chiede accesso ai file: mancano trasferimento file e registrazione. Punta ad Android 16 (API 36), il minimo di Google Play. Non ancora distribuito ai clienti: manca il collaudo su un telefono vero.

### Corretto
- Un PC Windows che si spegne non firma piu' le richieste all'API con una chiave che non e' la sua. Il client rilegge la chiave dal file di configurazione alla prima firma, 3 secondi dopo l'avvio; se in quel momento il file non si legge piu' (Remotek riavviato mentre Windows si spegne) ne generava una nuova: l'API rifiutava la richiesta e la sorveglianza segnalava un PC reinstallato (visto il 27 e 28/12/2026). Ora usa la chiave che lo stesso processo ha letto all'avvio (hbb_common `4d16482`).

## [remotek-1.4.9-15] - 2026-12-22
Base upstream: RustDesk 1.4.9, con le stesse due correzioni di RustDesk 1.5.0
del -4. Exe e `remotek-cli.exe` firmati da INFINITEK S.R.L. come il -14.
Sorgenti al tag `remotek-1.4.9-15` di remotek-client e remotek-hbb-common
(hbb_common `643ee42`, lo stesso dal -6). **Per chi installa**: niente cambia
verso il -14 per tunnel, terminale, exec e `custom.txt`. Lo schermo
dell'agente (ADR-0039) si usa solo sulle macchine Infinitek autorizzate, non
sui PC dei clienti; senza clic entra solo dove la configurazione firmata
elenca `schermo`, e vuole l'API 0.15.0 o successiva.

### Aggiunto
- `remotek-cli schermo <ID>` (ADR-0039, fase A, solo Linux): una sessione di controllo normale col PC, accettata dal cliente come per un tecnico, per l'agente che lavora sullo schermo; solo verso gli ID del file `--ammessi`; il pilota chiede da un socket Unix lo stato, l'ultimo fotogramma ridotto (`osserva`), un dettaglio a piena risoluzione (`zoom`) e le azioni (`agisci`: clic, doppio, destro, trascina, scrivi, tasto, rotella, ognuna con l'esito di quello che e' cambiato sullo schermo; si ferma se lo schermo attorno al punto e' cambiato o se una persona muove il mouse del PC, fino a `riprendi`); ogni immagine, comando e azione resta nella cartella `--registro` (del testo scritto solo la lunghezza). Il PC non cambia.
- `remotek-cli schermo`: quando una persona muove il mouse del PC l'agente va in pausa e lo dice nella chat della sessione (la casella "Scrivi un messaggio" della finestra di Remotek sul PC); riparte da solo dopo 10 s in cui il mouse non si muove, subito se la persona scrive `continua` (o `play`, `▶`); con `stop` (o `fermo`, `■`) la persona tiene fermo l'agente, anche quando non e' in pausa, finche' non scrive di ripartire. Il pilota vede nello stato se e' fermo, fra quanto riparte e chi l'ha fatto ripartire. Del messaggio della persona il registro tiene solo cosa si e' riconosciuto, mai il testo. Il PC non cambia.
- Lo schermo dell'agente (ADR-0039, fase B, prima parte): `remotek-cli schermo` chiede all'API un lasciapassare di schermo (`--durata <secondi>`, da 60 a 28800, 3600 senza) e lo manda al PC nel login; se l'API lo rifiuta esce prima di collegarsi col suo messaggio. Il PC aggiornato mostra al cliente "L'agente AI <agente> (di <tecnico>) vuole vedere lo schermo e usare mouse e tastiera per al massimo N minuti" (e in inglese), la scheda del connection manager dice "Agente AI" e il cliente puo' chiudere da li'; rifiuta il login se il lasciapassare non e' valido; chiude la sessione alla fine della durata (il CLI esce con 4) e scrive una riga nel registro del servizio con agente, tecnico, orari, motivo e quanti eventi di mouse e tastiera ha ricevuto e scartato, mai i tasti; rifiuta un login ripetuto prima del clic se il primo o il nuovo porta un lasciapassare. Con un PC che non sa del lasciapassare (fino al -14) il CLI prosegue come prima e lo dice su stderr e in `stato`, che ora riporta anche la fase e i secondi che restano.
- `remotek-cli schermo`: il comando `elementi` del pilota (ADR-0039, fase B) chiede al PC l'elenco degli elementi della finestra in primo piano (nome, tipo, rettangolo, stato; mai il valore dei campi password) e le azioni `clic`, `doppio`, `destro` e `rotella` accettano `elemento` al posto delle coordinate; l'elenco consegnato resta nel registro. Il PC Windows lo legge con UI Automation e lo da' solo allo schermo dell'agente (lasciapassare di schermo valido), mai con lo schermo bloccato, e lo dichiara (`remotek_elementi`); con un PC che non lo dichiara `elementi` risponde `non_disponibile`. Gli elenchi chiesti contano nella riga finale dello schermo nel log del PC.
- Lo schermo dell'agente (ADR-0039, fase B, seconda parte): il PC lascia passare dall'agente solo video, mouse, tastiera, chat e scelta del monitor, e verso l'agente solo video, cursore e chat; appunti, file, audio, chiamate vocali, modalita' privacy, blocco dell'input, riavvio, scambio dei lati, terminale e registrazione restano spenti, anche se il cliente prova a riaccenderli dalla scheda (dove l'interruttore torna indietro solo per la modalita' privacy). Alla schermata di blocco, prima dell'accesso e sul desktop sicuro (UAC) il PC scarta mouse e tastiera dell'agente e lo dice al CLI, che in `stato` riporta `input_bloccato` e con `agisci` risponde `input_bloccato`, anche se il blocco arriva fra un'azione e l'altra; nel dubbio (sessione o desktop illeggibili) l'input resta bloccato. Sul server non presidiato lo schermo entra senza clic se la configurazione firmata elenca `schermo`. Il PC dichiara `remotek_schermo`: `remotek-cli schermo` lavora in fase B solo con un PC aggiornato.
- `remotek-cli terminal`, `exec` e `tunnel` accettano `--relay`: vanno subito dal relay del server senza provare la connessione diretta, per i PC dietro reti dove la diretta si apre ma non passa (i servizi fissi risparmiano il primo tentativo; remotek-client#91).

### Corretto
- `remotek-cli schermo`: la pausa per la persona al mouse non scattava mai, perche' il CLI spegneva il cursore remoto e senza quello il PC non manda la posizione del mouse; ora la chiede (la forma del cursore che arriva con lei si scarta).
- `remotek-cli` (tunnel, terminal, exec): quando la connessione diretta col PC si apre ma il PC non risponde (usciva con "deadline has elapsed", per esempio da una rete con IP pubblico diverso da quello del server verso un PC dietro NAT), riprova una volta dal relay del server, come il pulsante del client grafico, e lo dice su stderr (remotek-client#90).

## [remotek-1.4.9-14] - 2026-12-11
Base upstream: RustDesk 1.4.9, con le stesse due correzioni di RustDesk 1.5.0
del -4. **Primo exe firmato da INFINITEK S.R.L.** (Azure Artifact Signing,
ADR-0038): l'exe autoestraente, `remotek-cli.exe` e i file interni dell'app
portano la firma Authenticode di INFINITEK S.R.L. con marca temporale.
Sorgenti al tag `remotek-1.4.9-14` di remotek-client e remotek-hbb-common
(hbb_common `643ee42`, lo stesso dal -6). E' il -13 con il build corretto
per l'immagine nuova dei runner Windows (remotek-client#88): il -13 resta
solo un tag, il suo build dal tag non e' arrivato in fondo e non si
distribuisce. **Per chi installa**: niente cambia verso il -12 per tunnel,
terminale, exec e `custom.txt`; Windows mostra "INFINITEK S.R.L." come
editore al posto di "Autore sconosciuto".

### Modificato
- L'exe e `remotek-cli.exe` sono firmati da INFINITEK S.R.L. (remotek-client#85).

### Corretto
- Il pannello di sinistra della home scorre: sugli schermi bassi (1280x800, 1366x768) il riquadro "Installa" del programma non installato restava tagliato e si vedeva solo ingrandendo la finestra; ora si raggiunge con la rotella o la barra di scorrimento (remotek-client#86).

## [remotek-1.4.9-13] - 2026-12-11
Base upstream: RustDesk 1.4.9, con le stesse due correzioni di RustDesk 1.5.0
del -4. **Primo exe firmato da INFINITEK S.R.L.** (Azure Artifact Signing,
ADR-0038): l'exe autoestraente, `remotek-cli.exe` e i file interni dell'app
portano la firma Authenticode di INFINITEK S.R.L. con marca temporale.
Sorgenti al tag `remotek-1.4.9-13` di remotek-client e remotek-hbb-common
(hbb_common `643ee42`, lo stesso dal -6). **Per chi installa**: niente
cambia verso il -12 per tunnel, terminale, exec e `custom.txt`; Windows
mostra "INFINITEK S.R.L." come editore al posto di "Autore sconosciuto".

### Modificato
- L'exe e `remotek-cli.exe` sono firmati da INFINITEK S.R.L. (remotek-client#85).

### Corretto
- Il pannello di sinistra della home scorre: sugli schermi bassi (1280x800, 1366x768) il riquadro "Installa" del programma non installato restava tagliato e si vedeva solo ingrandendo la finestra; ora si raggiunge con la rotella o la barra di scorrimento (remotek-client#86).

## [remotek-1.4.9-12] - 2026-11-15
Base upstream: RustDesk 1.4.9, con le stesse due correzioni di RustDesk 1.5.0
del -4. Exe Windows x86_64 **non firmato**, sorgenti al tag `remotek-1.4.9-12`
di remotek-client e remotek-hbb-common (hbb_common `643ee42`, lo stesso
dal -6). Nello stesso build c'e' `remotek-cli.exe` per Windows, attestato e
non firmato come l'exe. E' il -11 col disegno definitivo del logo, e la
versione che esce col sito Infinitek al posto del -11, che resta solo un
tag e non si distribuisce. **Per chi installa**: niente cambia verso il -11.

### Modificato
- Logo della home e icone col disegno definitivo del logo Infinitek (nastro centrale dell'infinito ridisegnato).

## [remotek-1.4.9-11] - 2026-11-14
Base upstream: RustDesk 1.4.9, con le stesse due correzioni di RustDesk 1.5.0
del -4. Exe Windows x86_64 **non firmato**, sorgenti al tag `remotek-1.4.9-11`
di remotek-client e remotek-hbb-common (hbb_common `643ee42`, lo stesso
dal -6). Nello stesso build c'e' `remotek-cli.exe` per Windows, attestato e
non firmato come l'exe. La versione che esce col sito Infinitek: logo e
icone nuovi, frasi del cliente al "voi", e "Aggiorna" che non cancella piu'
il `custom.txt`. **Per chi installa**: niente cambia verso il -10 per
tunnel, terminale ed exec; i `custom.txt` gia' consegnati restano validi e,
da questa versione, restano anche quando si aggiorna dalla finestra.

### Modificato
- Logo e icone ufficiali Infinitek, rifatti in vettoriale: nella home il logo intero (infinito, INFINITEK e slogan) nella versione chiara sul tema chiaro e scura sul tema scuro; icone dell'exe, della finestra, della barra delle applicazioni, dell'area di notifica e del connection manager col solo infinito, piu' nitide.
- Le frasi che il cliente legge su Windows danno del "voi", come il sito Infinitek: il testo sotto l'ID della home ("dopo che l'avete accettata"), il riquadro che invita a installare ("fate clic") e la pagina di installazione ("accettate i termini"). Pulsanti e menu non cambiano.

### Corretto
- **Per chi installa**: aggiornare dalla finestra ("Aggiorna" nella home, che apre la pagina di installazione) non cancella piu' il `custom.txt` della cartella di installazione: il server non presidiato perdeva l'accesso senza clic e tornava a chiedere il clic al cliente (collaudo del -10). Il file passa dalla vecchia cartella alla nuova; la disinstallazione lo toglie come prima.

## [remotek-1.4.9-10] - 2026-11-08
Base upstream: RustDesk 1.4.9, con le stesse due correzioni di RustDesk 1.5.0
del -4. Exe Windows x86_64 **non firmato**, sorgenti al tag `remotek-1.4.9-10`
di remotek-client e remotek-hbb-common (hbb_common `643ee42`, lo stesso
dal -6). Nello stesso build c'e' `remotek-cli.exe` per Windows, attestato e
non firmato come l'exe. Correzioni del collaudo del -9: il tunnel
dell'agente regge via relay, e testi del CLI e della finestra di exec.
**Per chi installa**: il tunnel vuole `remotek-cli` e Remotek sul PC tutti e
due del -10 (il -9 chiude dopo 10 s di silenzio). `terminal` ed exec non
cambiano verso il -9. I `custom.txt` gia' consegnati restano validi.

### Corretto
- **Per l'agente AI**: il tunnel via relay non cade piu' dopo mezzo minuto
  senza traffico (collaudo 32(e): un client SQL fermo faceva chiudere a hbbr
  la coppia dopo 30 s). Ognuno dei due capi, se per 10 s non ha mandato
  niente, manda un segno di vita di un byte; non conta come traffico, quindi
  il PC chiude ancora dopo un'ora senza dati. **Rottura verso il
  `remotek-1.4.9-9`**: un PC o un `remotek-cli` del -9 legge il segno di vita
  come messaggio malformato e chiude il tunnel dopo 10 s di silenzio; CLI e
  PC vanno aggiornati insieme (il -9 e' solo sulla VM di collaudo; il -8
  pubblicato non ha il tunnel).
- Nella finestra della richiesta lo script e' a larghezza fissa anche su
  Windows (Consolas; prima il carattere di sistema, collaudo 28(g)), e le
  righe lunghe scorrono di lato invece di andare a capo.
- **Per l'agente AI**: quando il PC chiude la connessione del tunnel prima di
  lasciarlo entrare, `remotek-cli tunnel` dice il motivo che il PC manda (per
  esempio il rifiuto dal connection manager) invece di "connessione chiusa
  dal PC"; senza motivo, dopo aver scritto di aspettare il cliente, scrive
  che il cliente ha rifiutato o non ha risposto.
- **Per l'agente AI**: `remotek-cli` (`terminal`, `exec`, `tunnel`) scrive
  "in attesa che il cliente accetti" solo quando il PC aspetta davvero il
  clic, non piu' anche sul server non presidiato che lascia entrare senza
  clic (collaudo 33(a), 34(d)).

## [remotek-1.4.9-9] - 2026-11-06
Base upstream: RustDesk 1.4.9, con le stesse due correzioni di RustDesk 1.5.0
del -4. Exe Windows x86_64 **non firmato**, sorgenti al tag `remotek-1.4.9-9`
di remotek-client e remotek-hbb-common (hbb_common `643ee42`, lo stesso
dal -6 al -8). Nello stesso build c'e' `remotek-cli.exe` per Windows,
attestato come l'exe e come lui non firmato. Con exec il cliente vede lo
script prima di scegliere, e il PC esegue solo quello (ADR-0035). Porta il
tunnel dell'agente verso le porte del PC (ADR-0036) e, dove il `custom.txt`
firmato le elenca, verso altre macchine della rete del cliente (ADR-0037),
col clic e senza clic sul server non presidiato.
**Per chi installa**: `remotek-cli` e Remotek sul PC vanno aggiornati
insieme. Con exec il CLI nuovo contro un PC del -7 o del -8 esce con 126 dopo
il clic del cliente, senza eseguire niente; il CLI del -8 contro un PC nuovo
ha il login rifiutato. Il tunnel vuole tutti e due del -9: contro un PC
del -8 il CLI esce con 1. `terminal` non cambia. I `custom.txt` gia'
consegnati restano validi: il tunnel vuole il clic e va solo a `127.0.0.1`;
per il tunnel senza clic o verso altre macchine serve un `custom.txt` nuovo,
firmato con `remotek-agente-porte` o `remotek-agente-destinazioni` dallo
strumento dell'ombrello.

### Aggiunto
- **Per l'agente AI**: `remotek-cli tunnel <ID> <locale>:<porta> ...` apre un
  tunnel verso le porte di un PC (per esempio SQL Server e Tomcat) senza la
  VPN del cliente (ADR-0036): una sola connessione per sessione, con piu'
  connessioni TCP dentro, un lasciapassare e un clic. Il CLI ascolta solo su
  `127.0.0.1`; il cliente vede chi chiede il tunnel, verso quali porte e per
  quanti minuti al massimo, e accetta o rifiuta; il connection manager resta
  visibile finche' il tunnel c'e'. Il PC lo dichiara (`remotek_tunnel`): un
  PC che non lo dichiara non apre niente e il CLI esce con 126; un PC fino
  al -8 rifiuta dopo il clic del cliente (non sa collegarsi) e il CLI esce
  con 1.
- **Per l'agente AI**: sul server non presidiato (`remotek-agente` =
  `non-presidiato`) il tunnel entra senza clic se il `custom.txt` firmato
  nomina `tunnel` in `remotek-agente-capacita` ed elenca nella chiave nuova
  `remotek-agente-porte` (per esempio `1433,8080`) tutte le porte che il
  tunnel chiede, col lasciapassare da utente o da amministratore. Una porta
  fuori dall'elenco, o una delle due chiavi assente, e il tunnel vuole il
  clic come prima; la chiave delle porte malformata (vuota, porta 0 o oltre
  65535, ripetuta, spazi, zeri davanti) lascia il clic e scrive una riga
  ERROR nel registro del servizio. Terminale ed exec non cambiano. Nulla
  cambia per i `custom.txt` gia' consegnati: senza la chiave delle porte il
  tunnel vuole sempre il clic; per il tunnel senza clic serve un `custom.txt`
  nuovo, firmato.
- **Per l'agente AI**: `remotek-cli tunnel <ID> <locale>:<indirizzo>:<porta>`
  porta il tunnel anche a un'altra macchina della rete del cliente vista dal
  PC (per esempio il database su un server diverso da quello con Remotek),
  solo se il `custom.txt` firmato di quel PC la elenca nella chiave nuova
  `remotek-agente-destinazioni` (voci `indirizzo:porta` separate da `,`, per
  esempio `10.0.0.5:1433`) e la porta sta fra quelle del lasciapassare
  (ADR-0037). Vale col clic e senza clic. La finestra della richiesta e la
  voce del connection manager elencano anche le destinazioni esterne; il
  registro del servizio scrive flussi e byte per destinazione. Il PC lo
  dichiara (`remotek_tunnel_destinazioni`): verso un PC che non lo dichiara
  il CLI esce con 126 solo se la riga di comando chiede un'altra macchina.

### Corretto
- **Per l'agente AI**: fino al -8 l'help di `remotek-cli exec` e questo
  changelog (al -7) dicevano che il cliente vede lo script "prima che
  parta": lo vedeva solo dopo aver accettato, nel riquadro "Script". Ora lo
  vede prima della scelta (sotto, "Sicurezza").
- Con la scheda di una sessione terminale o exec precedente ancora aperta,
  accanto a una richiesta nuova il connection manager mostrava il pannello
  vuoto "Terminale - Sola lettura": ora il pannello resta vuoto finche' la
  richiesta non e' accettata e si riempie col primo output.

### Sicurezza
- **Per l'agente AI**: con exec la finestra della richiesta mostra lo script
  intero sopra i pulsanti, prima che il cliente scelga, sia coi pulsanti di
  sempre sia nella scelta dell'amministratore, nella stessa forma del
  riquadro "Script" (caratteri di controllo e invisibili resi visibili). Lo
  script arriva col login; il PC lo rifiuta prima di mostrare la richiesta se
  manca, se e' oltre i limiti o se non ha un lasciapassare valido di exec, ed
  esegue solo uno script uguale byte per byte a quello mostrato: se no non
  parte, e il cliente e l'agente leggono perche' (ADR-0035). Vale anche
  senza clic sul server non presidiato.
- Il tunnel dell'agente si collega solo all'indirizzo `127.0.0.1` del PC
  (mai un nome, mai `localhost`) e solo alle porte firmate nel lasciapassare
  (da 1 a 8, per al massimo 8 ore); il PC lo chiude alla durata firmata e
  scrive nel registro chi, verso quali porte, quanto e quanti byte, mai il
  contenuto. Un login del tunnel (port forward con host vuoto e porta 0)
  senza lasciapassare, o con uno non valido o non di tunnel, e' rifiutato:
  non ricade mai sul port forward di upstream. Il port forward dei tecnici
  (host e porta) non cambia, anche con la "Password del SO" salvata.
  Il traffico del tunnel resta cifrato con la chiave della sessione.
- Il tunnel verso una macchina diversa da `127.0.0.1` si apre solo verso le
  coppie indirizzo e porta che il `custom.txt` firmato del PC elenca in
  `remotek-agente-destinazioni` (IPv4 scritti per intero, mai nomi, mai una
  risoluzione DNS; vietati `127.0.0.0/8`, `0.0.0.0/8`, `255.255.255.255` e il
  multicast), e solo con una porta del lasciapassare: chi ha il lasciapassare
  non raggiunge altre macchine della rete del cliente se il titolare non le
  ha autorizzate nella configurazione firmata. La chiave si legge solo dal
  `custom.txt` firmato; malformata vale come assente (solo `127.0.0.1`) e
  scrive una riga ERROR nel registro del servizio. Nulla cambia per i
  `custom.txt` gia' consegnati: senza la chiave il tunnel va solo a
  `127.0.0.1`, come prima.

## [remotek-1.4.9-8] - 2026-11-05
Base upstream: RustDesk 1.4.9, con le stesse due correzioni di RustDesk 1.5.0
del -4. Exe Windows x86_64 **non firmato**, sorgenti al tag `remotek-1.4.9-8`
di remotek-client e remotek-hbb-common (hbb_common `643ee42`, lo stesso del
-6 e del -7). Nello stesso build c'e' `remotek-cli.exe` per Windows, attestato
come l'exe e come lui non firmato; il CLI non cambia dal -7. Corregge i due
difetti trovati dal collaudo del -7: sul server non presidiato il connection
manager si riduceva a icona dopo 3 secondi, e con exec la riga di fine col
codice non si vedeva mai. Porta l'exec senza clic sul server non presidiato,
solo dove il `custom.txt` firmato lo elenca (ADR-0033, passo 7).
**Per chi installa**: come per il -7. Si installa sopra la versione
precedente. I `custom.txt` gia' consegnati restano validi e danno senza clic
solo il terminale; per l'exec senza clic serve un `custom.txt` nuovo, firmato
con `remotek-agente-capacita` dallo strumento dell'ombrello.

### Aggiunto
- **Per l'agente AI**: sul server non presidiato (`remotek-agente` =
  `non-presidiato`) anche exec puo' entrare senza clic, se il `custom.txt`
  firmato di quel PC lo elenca nella chiave nuova `remotek-agente-capacita`
  (per esempio `terminale,exec`; ADR-0033, passo 7). Solo col lasciapassare
  valido da amministratore, e gira come SYSTEM come il terminale senza clic;
  exec da utente resta col clic. Con `exec` senza `terminale` il terminale
  torna col clic. Senza la chiave non cambia niente per i `custom.txt` gia'
  consegnati: senza clic solo il terminale, come prima.

### Corretto
- **Per l'agente AI**: con exec i riquadri del connection manager si
  chiamano "Script", "Output" ed "Errore": prima stdout e stderr avevano
  solo un numero, "(0)" e "(-2)", e il cliente non capiva quale fosse
  l'output e quale gli errori. Il terminale resta com'era.

### Sicurezza
- Una chiave `remotek-agente-capacita` malformata (vuota, nome sconosciuto o
  ripetuto, spazi, maiuscole) spegne ogni senza clic sul server, terminale
  compreso: vale il clic del cliente, e il registro del servizio lo dice con
  una riga ERROR.
- Il connection manager non si riduce piu' a icona da solo quando c'e' una
  sessione terminale o exec: prima spariva dopo 3 secondi, anche sul server
  non presidiato, dove chi e' alla console non lo vedeva mai e non poteva
  chiudere la sessione; e spariva anche dopo "Accetta" o "Eleva". Quando una
  sessione autorizzata finisce da sola (finisce lo script, esce la shell, si
  chiude l'agente, cade la rete) la scheda resta nel connection manager, come
  chiusa, con tutto l'output e, con exec, la riga di fine col codice, finche'
  il cliente la chiude (prima spariva nell'istante in cui l'agente chiudeva,
  e la riga di fine non si vedeva mai). Una richiesta rifiutata o abbandonata
  prima del clic, e una sessione chiusa dal cliente con "Disconnetti",
  spariscono come prima.
- **Per l'agente AI**: quando l'agente esegue uno script, la scheda della
  connessione nel connection manager dice "Esecuzione di comandi" invece di
  "Terminale", da utente come da amministratore (ADR-0033). Lo dice solo il
  lasciapassare verificato dell'API, mai quello che dichiara chi si collega.

## [remotek-1.4.9-7] - 2026-11-02
Base upstream: RustDesk 1.4.9, con le stesse due correzioni di RustDesk 1.5.0
del -4. Exe Windows x86_64 **non firmato**, sorgenti al tag `remotek-1.4.9-7`
di remotek-client e remotek-hbb-common (hbb_common `643ee42`, lo stesso del
-6). Nello stesso build c'e' `remotek-cli.exe` per Windows, attestato come
l'exe e come lui non firmato. Porta exec per l'agente AI (ADR-0033): lo
script intero col suo lasciapassare, mostrato al cliente nel connection
manager prima che parta, con stdout, stderr e codice d'uscita separati.
Porta anche l'ingresso dell'agente sul PC dove Remotek non e' installato e
gira come amministratore (ADR-0028), e la dichiarazione di trascrizione e
vista del terminale al controllante (ADR-0034).
**Per chi installa**: come per il -6 (API `api-v0.8.0` o seguente con la
chiave dei lasciapassare accesa per l'agente, orologio entro 5 minuti ed
entro 30 secondi per il lasciapassare); per exec serve l'API `api-v0.14.0`
o seguente, che da' il lasciapassare con la capacita' `exec`. Si installa
sopra la versione precedente.
**Per l'agente AI**: `remotek-cli` del -7 non apre ne' terminale ne' exec su
un PC con un client che non dichiara trascrizione e vista, cioe' ogni client
fino al -6: esce con 126. Prima di usarlo, i PC vanno aggiornati al -7.

### Aggiunto
- **Per l'agente AI**: il PC accetta il lasciapassare dell'API per eseguire
  script (`v` = 2, capacita' `exec`), da amministratore o da utente
  (ADR-0033). Da utente non apre mai la finestra dell'amministratore, ne'
  SYSTEM, ne' il senza clic dei server non presidiati, che resta solo per il
  terminale. Con exec da amministratore la finestra del cliente dice che
  l'agente chiede di eseguire comandi come amministratore. Gli altri
  lasciapassare `v` = 2 (terminale, file, tunnel, schermo) valgono come
  nessun lasciapassare.
- **Per l'agente AI**: sul PC Windows dove Remotek non e' installato e gira
  come amministratore (l'Administrator predefinito, o UAC spento) l'agente
  entra, terminale o exec, col lasciapassare da amministratore e il consenso
  del cliente: la finestra ha due scelte, "Accetta come amministratore" e
  "Rifiuta", e dice che su quel PC l'agente puo' entrare solo cosi'
  (ADR-0028).
- **Per l'agente AI**: `remotek-cli terminal` riconosce i due rifiuti del PC
  con Remotek non installato e dice cosa fare: rilanciare con
  `--amministratore` (il PC accetta l'agente solo come amministratore), o
  senza (li' l'amministratore non c'e'). Non rilancia da solo.
- **Per l'agente AI**: col lasciapassare di exec il PC esegue uno script
  intero senza pseudo-console e ne rimanda stdout, stderr e codice d'uscita
  separati (ADR-0033). Consenso, lasciapassare, trascrizione e utente sono
  quelli del terminale; alla chiusura muoiono anche i processi lanciati dallo
  script.
- **Per l'agente AI**: con exec il cliente vede nel connection manager anche
  lo script, intero e prima del suo output, fra una riga d'inizio e una di
  fine: exec non ha l'eco della shell che col terminale mostra i comandi
  (ADR-0021, regola 6). Col terminale non cambia niente.
- **Per l'agente AI**: `remotek-cli exec <ID>` esegue sul PC lo script letto
  da stdin (al massimo 32 KiB e 2000 righe, controllati prima di collegarsi)
  e rimanda stdout e stderr separati, uscendo col codice dello script; da
  utente o con `--amministratore`, sempre col lasciapassare di exec e il clic
  del cliente. Con un PC che non conosce exec si ferma senza mandare niente
  (ADR-0033).

### Corretto
- Su quel PC il terminale senza lasciapassare da amministratore si rifiutava
  solo dopo che il cliente aveva accettato nella finestra, dicendo di
  installare il client: ora si rifiuta subito, senza finestra.
- Dove Remotek non e' installato e gira senza permessi di amministratore, chi
  chiedeva l'amministratore riceveva la shell da utente: ora il collegamento
  si rifiuta subito, senza finestra.
- **Per l'agente AI**: `remotek-cli exec` usciva col codice del PC anche
  quando il PC chiudeva il terminale prima che lo script partisse, come se
  lo script fosse finito: ora e' un errore ("il PC ha chiuso il terminale
  prima dello script") ed esce con 1.
- **Per l'agente AI**: `remotek-cli exec` usciva con 2, come per uno script
  oltre i limiti, anche quando stdin non si leggeva: ora esce con 1, il
  codice degli errori; lo script oltre i limiti resta 2.

### Sicurezza
- Il PC dichiara al controllante che trascrive la sessione terminale e la
  mostra al cliente nel connection manager (ADR-0034): sono due voci nelle
  informazioni che il PC manda all'inizio della connessione, che il client
  grafico ignora. Servono a `remotek-cli`, che con un client vecchio non
  sapeva se la sessione sarebbe stata trascritta.
- `remotek-cli` non apre ne' il terminale ne' exec su un PC che non dichiara
  la trascrizione e la vista del terminale: non gli manda niente, esce con
  126 e dice di aggiornare Remotek sul PC (remotek-1.4.9-7 o seguente). Il
  cliente ha gia' accettato e vede la connessione chiudersi subito. L'agente
  lavora solo sui PC con un client che le dichiara; non c'e' modo di forzare.
- Con exec il cliente vede sempre lo script intero e distinto da tutto il
  resto, in un riquadro suo che nessun output raggiunge: ogni riga col suo
  prefisso e uno stile suo, le righe d'inizio, di fine e di chiusura con uno
  stile che ne' lo script ne' l'output possono imitare, nessun carattere di
  controllo o Unicode invisibile nascosto; uno script piu' lungo di quanto il
  connection manager tiene (32 KiB o 2000 righe) non si esegue. Stdout e
  stderr hanno riquadri loro, in forma visibile, quindi non possono
  cancellare, riscrivere o spingere fuori lo script mostrato; oltre circa
  10000 righe un riquadro di output perde il suo inizio, che resta nella
  trascrizione. Una riga finale dice come e' finito lo script, anche quando
  non e' partito o e' stato rifiutato; non c'e' quando lo chiude il
  controllante, quando la connessione cade o quando si chiude dopo un'ora
  senza attivita'. Uno script partito che esce col codice riservato al "non
  partito" (1381255937) si riporta 1381255938. Anche su Windows, col
  servizio installato, uno script che chiude a forza il proprio helper con
  quel codice si riporta 1381255938: l'helper dice al servizio che lo script
  e' partito prima di dargli lo script. La trascrizione non cambia.

## [remotek-1.4.9-6] - 2026-10-26
Base upstream: RustDesk 1.4.9, con le stesse due correzioni di RustDesk 1.5.0
del -4. Exe Windows x86_64 **non firmato**, sorgenti al tag `remotek-1.4.9-6`
di remotek-client e remotek-hbb-common (hbb_common `643ee42`). Nello stesso
build c'e' `remotek-cli.exe` per Windows, attestato come l'exe e come lui non
firmato. Corregge il KO del collaudo del -4 e del -5 al caso 26: col
`custom.txt` firmato il servizio ripartiva in ciclo per il programma di
supporto della stampante remota, che non c'e' piu'.
**Per chi installa**: come per il -5 (API `api-v0.8.0` o seguente con la
chiave dei lasciapassare accesa per l'agente, orologio entro 5 minuti ed
entro 30 secondi per il lasciapassare). Si installa sopra la versione
precedente, e l'installazione toglie la stampante "Remotek Printer" se
c'era. Le capacita' nuove dei lasciapassare dell'API 0.14.0 (exec, file,
tunnel, schermo) il PC col -6 non le accetta ancora: il terminale resta
com'era.
**Per l'agente AI**: `remotek-cli` anche per Windows, con una cartella di
configurazione sua; su Linux chi aggiorna il CLI rifa' il `login` (righe
sotto).

### Aggiunto
- **Per l'agente AI**: `remotek-cli` si costruisce anche per Windows x86_64,
  con gli stessi comandi di Linux (ADR-0033). Su Windows stdin e stdout vanno
  rediretti (pipe o file): su una console i byte non UTF-8 sono rifiutati.
- `remotek-cli` ha una cartella di configurazione sua (`<nome dell'app>-cli`),
  separata da quella del client grafico dello stesso utente: il suo `login`
  non tocca piu' l'account, l'ID e le chiavi del client. **Su Linux chi
  aggiorna il CLI rifa' il `login`**: prima `remotek-cli logout` col CLI
  vecchio, cosi' il token non resta nella cartella di prima. L'ID del CLI
  sta nella sua cartella ma si calcola come quello del client (dall'indirizzo
  MAC): sulla stessa macchina di norma coincide. Le impostazioni di rete del
  client grafico (proxy, opzioni) non passano piu' al CLI.

### Rimosso
- La stampante remota ("Remotek Printer"): non si installa piu', e
  installando o aggiornando il client sopra una versione precedente quella
  gia' installata si toglie. Chi controlla non riceve piu' sulla propria
  stampante quello che si stampa sul PC controllato: il documento va
  salvato e trasferito con il trasferimento file. Il programma di
  supporto della stampante non era compilato da noi e faceva uscire il
  servizio (riga sotto).

### Corretto
- Il servizio dei server non presidiati (`custom.txt` firmato) non riparte
  piu' in ciclo: usciva dopo circa 150 ms dall'avvio a causa del programma
  di supporto della stampante remota (collaudo di `remotek-1.4.9-4` e `-5`,
  caso 26).

### Sicurezza
- Il servizio non scrive piu' la propria configurazione nel log di trace:
  con il livello di log al massimo vi finivano la chiave privata del PC, il
  salt, l'ID cifrato e la password permanente (REM-2026-009; hbb_common
  `643ee42`).

## [remotek-1.4.9-5] - 2026-10-26
Base upstream: RustDesk 1.4.9, con le stesse due correzioni di RustDesk 1.5.0
del -4. Exe Windows x86_64 **non firmato**, sorgenti al tag `remotek-1.4.9-5`
di remotek-client e remotek-hbb-common (hbb_common `df5cf4f`, lo stesso di
`remotek-1.4.9-4`). Con l'exe c'e' `remotek-cli` per Linux. Corregge il KO
del collaudo del -4 al caso 20(d): il terminale da utente non partiva con
l'Administrator predefinito.
**Per chi installa**: come per il -4 (API `api-v0.8.0` o seguente con la
chiave dei lasciapassare accesa per l'agente, orologio entro 5 minuti ed
entro 30 secondi per il lasciapassare, si installa sopra la versione
precedente). Il -4 non e' stato pubblicato: dal -3 o da prima si passa
direttamente al -5.
**Per l'agente AI**: `remotek-cli terminal` esce con 125 se il terminale
non parte sul PC.

### Corretto
- Il terminale da utente con l'Administrator predefinito di Windows, o con
  un amministratore e UAC spento, parte: la shell ha di nuovo accesso alla
  pseudo-console (collaudo di `remotek-1.4.9-4`, caso 20(d)).
- `remotek-cli terminal` esce con un errore (codice 125, "il terminale non
  e' partito sul PC" su stderr) se il terminale non parte sul PC, invece di
  uscire con 0 come un terminale finito bene.

## [remotek-1.4.9-4] - 2026-10-25
Base upstream: RustDesk 1.4.9, piu' due correzioni di RustDesk 1.5.0 prese
una per una (REM-2026-008). Exe Windows x86_64 **non firmato**, sorgenti al
tag `remotek-1.4.9-4` di remotek-client e remotek-hbb-common (hbb_common
`df5cf4f`, lo stesso di `remotek-1.4.9-3`). Con l'exe c'e' `remotek-cli` per
Linux, per l'agente AI di Infinitek: quello del -3 non controlla l'accesso
dell'agente e non chiede il lasciapassare, e va sostituito.
**Per chi installa**: per il lasciapassare dell'agente AI serve l'API
`api-v0.8.0` o seguente con la chiave dei lasciapassare accesa
(`agente.lasciapassare-chiave`). Senza, il PC funziona e l'agente lavora
solo da utente, col clic del cliente. L'orologio del PC dev'essere giusto:
entro 5 minuti per la firma delle richieste, entro 30 secondi perche' il
lasciapassare dell'agente valga. Si installa sopra la
versione precedente. Un server accetta l'agente senza clic solo con un
`custom.txt` firmato da Infinitek che lo abilita (`remotek-agente` =
`non-presidiato`), server per server.
**Per i tecnici**: il terminale non gira mai da amministratore senza che lo
chieda qualcuno; la shell che finisce chiude la sessione col suo codice.

### Aggiunto
- **Per l'agente AI**: `remotek-cli terminal <ID> --amministratore` chiede
  all'API un lasciapassare per quel PC e lo manda nel login del terminale
  (ADR-0028). Se l'API lo rifiuta (PC fuori dalla rubrica del tecnico,
  funzione spenta) il CLI scrive il motivo ed esce con 1, senza collegarsi.
- Il PC verifica il lasciapassare dell'agente AI: firma dell'API Remotek,
  quel solo PC, entro 60 secondi (piu' 30 di tolleranza degli orologi), una
  volta sola. Nel registro delle connessioni dell'API la sessione risulta
  "agente verificato", e per ogni terminale il PC dice se la shell gira come
  amministratore.
- **Per i clienti**: quando l'agente AI chiede i permessi di amministratore
  con un lasciapassare valido, su un PC Windows con il client installato, la
  finestra di accettazione lo dice in chiaro ("<agente>, agente AI di
  <tecnico>, chiede i permessi di amministratore", coi nomi verificati
  dall'API) e offre tre scelte: "Accetta come amministratore" (la shell gira
  come amministratore di sistema), "Accetta come utente" (la shell da utente
  di sempre), "Rifiuta". Senza lasciapassare valido, fuori da Windows o col
  client non installato la finestra resta quella di prima. Nel registro delle
  connessioni il terminale accettato come amministratore risulta tale.
- **Per i server non presidiati**: su un server Windows col client
  installato e abilitato dal `custom.txt` firmato (`remotek-agente` =
  `non-presidiato`), l'agente AI con un lasciapassare valido apre il
  terminale come amministratore senza che nessuno accetti, anche se nessuno
  e' collegato al server, nemmeno alla schermata di accesso. Chi e' davanti
  al server vede la connessione nella
  finestra di Remotek e la puo' chiudere; nel registro delle connessioni il
  terminale risulta "agente verificato" e da amministratore, e il registro
  del servizio ha una riga "agente non presidiato" con agente, tecnico e ID
  di chi si collega. Senza l'abilitazione nel `custom.txt` resta la scelta
  del cliente.

### Corretto
- Il suggerimento dell'icona nell'area di notifica con una sola sessione
  diceva "1 sessioni": ora dice "1 sessione" (in inglese "1 session"; le
  altre lingue, che non hanno la frase, la mostrano in inglese).
- **Per i tecnici e l'agente AI**: sui PC Windows installati, la shell che
  finisce (`exit 3`) chiude subito il terminale col suo codice: il CLI esce
  con 3. Prima la sessione restava aperta finche' non la chiudeva il
  controllante, e il codice arrivava come 0.
- **Per l'agente AI**: `remotek-cli terminal <ID> --amministratore` con
  l'accesso scaduto o revocato al momento del lasciapassare toglie le
  credenziali e chiede di rifare `remotek-cli login`, come gli altri
  controlli; e chiede il lasciapassare solo dopo i controlli sul PC salvato
  (password, rubrica), cosi' un rifiuto locale non ne lascia uno mai usato.

### Sicurezza
- Il terminale sui PC Windows installati non gira piu' come amministratore
  senza che nessuno l'abbia chiesto. Con l'account Administrator
  predefinito, o con un amministratore e il controllo dell'account utente
  (UAC) spento, la shell aveva i permessi di amministratore (collaudo 20(d)):
  ora gira con quelli di un utente normale, per l'agente AI come per i
  tecnici. Se Windows non permette di toglierli, il terminale non parte e il
  controllante vede il motivo. Il terminale "da amministratore" con nome e
  password di un amministratore Windows resta com'era.
- `remotek-cli terminal` controlla sull'API, prima di collegarsi, che
  l'accesso dell'agente valga ancora e sia dello stesso tecnico. Prima un
  token revocato apriva comunque il terminale col nome salvato. Con
  l'accesso scaduto o revocato il CLI toglie le credenziali e chiede di
  rifare `remotek-cli login`; con l'API non raggiungibile non parte.
- Il lasciapassare dell'agente AI vale solo per il login del terminale che
  lo porta. Prima, se sulla stessa connessione a un login di terminale con
  un lasciapassare valido ne seguiva uno di desktop, l'audit del desktop
  riportava il lasciapassare del terminale.
- Lo scambio dei lati con un tecnico non eredita piu' il lasciapassare
  dell'agente AI di una richiesta precedente sulla stessa connessione.
- Il client non installato (portatile) che gira con i permessi di
  amministratore (avviato con "Esegui come amministratore", o aperto
  dall'account Administrator predefinito o da un amministratore con UAC
  spento) non apre piu' un terminale da amministratore senza che nessuno
  l'abbia chiesto: il terminale non parte e il controllante vede il motivo
  (installare il client, o aprirlo da un utente senza quei permessi).
- Prima del clic del cliente una richiesta di connessione non cambia piu'
  tipo (REM-2026-008, correzione portata da RustDesk 1.5.0). Prima un client
  modificato poteva chiedere un terminale e, con la finestra "Terminale"
  ancora aperta, rimandare la richiesta come desktop: il clic su "Accetta"
  autorizzava un desktop remoto completo. Ora una richiesta ripetuta con un
  altro tipo, un altro bersaglio o un altro ID si rifiuta. Il lasciapassare
  dell'agente AI vale solo nella prima richiesta della connessione, e ogni
  richiesta ripetuta riparte senza il terminale "da amministratore" chiesto
  da quella prima: nel registro delle connessioni la shell risulta sempre
  com'e' davvero.
- Lo scambio dei lati con un tecnico vale solo per il desktop remoto
  (correzione portata da RustDesk 1.5.0). Prima, con lo scambio, una
  sessione di terminale o un tunnel si aprivano senza il clic del cliente.
- Un lasciapassare dell'agente AI gia' usato resta rifiutato anche dopo un
  riavvio del servizio: i lasciapassare visti si scrivono su un file che
  possono leggere solo il sistema e gli amministratori. Prima stavano in
  memoria e, entro 90 secondi da un riavvio, uno intercettato si poteva usare
  una seconda volta. Se il file non si legge o non si scrive, il
  lasciapassare si rifiuta.
- Lo scambio dei lati non porta piu' nel desktop il terminale "da
  amministratore" chiesto prima sulla stessa connessione con le credenziali
  di Windows.
- Un terminale aperto alla schermata di accesso, con nessuno alla console
  (l'agente AI su un server non presidiato, o un terminale con nome e
  password di Windows), non manda piu' il suo output alla finestra di
  Remotek, che li' non c'e': la trascrizione nasce senza quella vista. Prima
  l'output della shell restava nella memoria del servizio, senza tetto, e chi
  effettuava poi l'accesso alla console lo riceveva tutto, anche da utente
  non amministratore. Ora chi accede vede la connessione, senza output, e la
  puo' chiudere. La trascrizione su file e l'audit restano.

## [remotek-1.4.9-3] - 2026-10-11
Base upstream: RustDesk 1.4.9. Exe Windows x86_64 **non firmato**, sorgenti
al tag `remotek-1.4.9-3` di remotek-client e remotek-hbb-common
(hbb_common `df5cf4f`, cambiato rispetto a `remotek-1.4.9-2`: server,
chiave e API bloccati). Con l'exe c'e' `remotek-cli` per Linux, per l'agente
AI di Infinitek.
**Per chi installa**: serve l'API `api-v0.5.0` sul server. Con una versione
precedente il PC funziona, ma le trascrizioni del terminale restano solo
sul PC e la firma delle richieste non si verifica. L'orologio del PC
dev'essere giusto, entro 5 minuti. Si installa sopra la versione
precedente. Server, chiave e API non si cambiano piu' dal PC: un PC di prova
su un altro server richiede un `custom.txt` firmato da Infinitek.
**Per i tecnici**: le sessioni terminale non restano aperte dopo la
chiusura e il cliente le vede nella sua finestra e puo' chiuderle.

### Aggiunto
- `remotek-cli`, client a riga di comando per Linux, per l'agente AI di
  Infinitek (non per i clienti; l'exe Windows non cambia). Per chi installa
  l'agente: `echo "$PASSWORD" | remotek-cli login <utente-agente>` (la
  password dell'account dell'agente si legge da stdin, una riga),
  `remotek-cli whoami` (ID, utente e tecnico), `remotek-cli logout`.
  Accetta solo account di agenti AI; i clienti vedranno l'agente come
  "Agente AI per <nome del tecnico>". Nessuna password dei PC dei clienti.
- `remotek-cli terminal <ID>`: il terminale del PC del cliente per l'agente AI,
  solo dopo che il cliente accetta la finestra, mai come amministratore. Uso:
  `remotek-cli terminal 123456789` (stdin va al terminale, l'uscita su stdout);
  `--attesa 300` per aspettare il clic fino a 5 minuti (default 120 secondi);
  `--righe 40 --colonne 120` per la dimensione (default 24x80, al massimo
  65535 ciascuna).
  Il CLI esce col codice del terminale (un codice fuori da 0-255 diventa 255).
  Lo 0 non prova che il comando sia riuscito: il PC manda 0 anche quando non
  conosce il codice della shell.
  La fine di stdin (Ctrl-D) chiude subito il terminale sul PC e ne termina
  la shell: il CLI esce con 255 e si perde l'uscita di un comando ancora in
  corso. Per avere il codice della shell si tiene stdin aperto e si manda
  `exit`.
- Le sessioni terminale (dell'agente AI e dei tecnici) si registrano dal PC
  del cliente: una copia va al server Remotek, dove il pannello la mostra e ne
  verifica l'integrita', e una resta sul PC, nella cartella `terminale` di
  Remotek (su Windows
  `C:\Windows\ServiceProfiles\LocalService\AppData\Roaming\Remotek\terminale`,
  su Linux `~/.config/remotek/terminale` dell'utente del servizio),
  un file per sessione, per 365 giorni: i file piu' vecchi si cancellano
  all'avvio del servizio.
- Il cliente vede la sessione terminale e puo' chiuderla: nella finestra
  delle connessioni in entrata, accanto alla scheda di una sessione
  terminale, si apre da solo il pannello con quello che la shell scrive,
  dalla prima riga, in sola lettura; il pulsante "Disconnetti" chiude la
  sessione e la shell sul PC. Il pulsante che apre e chiude il pannello ha
  l'icona dei file, non quella della chat.

### Modificato
- Impostazioni > Rete > Server ID/Relay mostra i valori di Remotek in sola
  lettura: non c'e' piu' "OK" ne' l'import dagli appunti, perche' server,
  chiave e API non si cambiano piu' sul PC (Sicurezza).
- Il link "sorgenti" del dialogo Informazioni porta ai sorgenti del tag da cui
  e' stato costruito l'exe (per esempio
  `https://github.com/labinfinitek/remotek-client/tree/remotek-1.4.9-3`); un
  exe costruito fuori da un tag porta al repo.
- **Per i tecnici**: una sessione terminale non resta piu' aperta dopo la
  disconnessione, nemmeno se lo si chiede dalla finestra del terminale
  ("persistente"): chiusa la connessione, la shell sul PC del cliente
  termina. Una shell che sopravvive restava fuori dalla registrazione e dal
  controllo del cliente.

### Sicurezza
- Il PC firma con la sua chiave le richieste all'API (scheda del PC,
  heartbeat, registro delle connessioni e dei file) (REM-2026-006). L'uuid
  che lega l'ID al PC il client lo manda anche al server ID in chiaro: chi
  osservava la rete poteva scrivere all'API a nome del PC. Col primo
  aggiornamento della scheda l'API registra la chiave del PC e da li' accetta
  da quel PC solo richieste firmate. **Per chi installa**: l'orologio del PC
  dev'essere giusto; con piu' di 5 minuti di scarto l'API rifiuta le
  richieste del PC (la scheda non si aggiorna, le connessioni non finiscono
  nel registro). Un PC reinstallato ha una chiave nuova: si cancella dal
  pannello e si lascia che si registri di nuovo.
- Le richieste all'API non ripiegano piu' sul canale TCP verso il server
  (REM-2026-005). Se l'HTTPS falliva, il client di upstream rimandava la
  richiesta via TCP, cifrata solo se il server faceva lo scambio di chiavi:
  chi si metteva in mezzo riceveva in chiaro l'uuid del PC, il token
  dell'account e il resto della richiesta, e poteva rispondere
  all'heartbeat con una strategia. Col server Remotek quel ripiego non
  riusciva mai, quindi non si perde niente.
- Server ID, chiave del server, server API e relay non si cambiano piu' sul
  PC. Fino a remotek-1.4.9-2 i campi di Impostazioni > Rete > "Server
  ID/Relay" erano vuoti (il client usava i valori di Remotek), ma chi li
  riempiva, o li cambiava con `--option`, `--config` o una strategia della
  console, mandava il PC su un altro server con un'altra chiave. Ora la
  finestra mostra i valori di Remotek e cio' che vi si scrive non viene
  salvato; il relay resta vuoto perche' lo indica il server. Spenta e
  bloccata anche l'opzione che, se una connessione HTTPS (per esempio
  verso l'API) falliva per il certificato, riprovava accettandone uno
  qualunque. Il comportamento dei PC non cambia: sono i valori che usavano
  gia'. Per puntare un PC a un server di prova serve un `custom.txt`
  firmato da Infinitek (hbb_common `df5cf4f`).

## [remotek-1.4.9-2] - 2026-10-01
Base upstream: RustDesk 1.4.9. Exe Windows x86_64 **non firmato**, sorgenti
al tag `remotek-1.4.9-2` di remotek-client e remotek-hbb-common
(hbb_common invariato rispetto a `remotek-1.4.9-1`).
**Per i tecnici**: con l'account Remotek collegato ci si connette di nuovo
ai PC; fino a `remotek-1.4.9-1` compreso bisognava uscire dall'account
(Corretto). Si installa sopra la versione precedente.

### Corretto
- Un tecnico collegato al suo account Remotek si connette di nuovo ai PC. Con
  l'account collegato il client chiedeva al server di cifrare lo scambio con
  cui si apre la sessione, e il server Remotek (hbbs ufficiale, open source)
  questo scambio non lo fa: il client aspettava e falliva con "Failed to secure
  tcp: deadline has elapsed", su qualunque PC, mentre senza account si
  collegava subito (collaudo del 2026-09-30, caso 19). Era cosi' anche negli
  eseguibili precedenti. Ora, collegato o no, il client apre la sessione nello
  stesso modo: quello di un client senza account, che e' il comportamento di
  RustDesk con il server open source. **Cosa resta uguale:** la sessione fra i
  due PC e' cifrata da un capo all'altro come prima; il token dell'account non
  va al server da `remotek-1.4.9-1`. **Correzione di una voce precedente:** la
  riga di `remotek-1.4.9-1` sul token (sezione Sicurezza) diceva che il
  collegamento fra client e server "resta cifrato come prima": non era vero,
  con il server Remotek non lo e' mai stato, ne' prima ne' dopo.

## [remotek-1.4.9-1] - 2026-09-29
Base upstream: RustDesk 1.4.9. Primo rilascio con tag: exe Windows x86_64
**non firmato** (Windows SmartScreen puo' avvisare al primo avvio), sorgenti
al tag `remotek-1.4.9-1` di remotek-client e remotek-hbb-common.
**Per i tecnici**: rispetto all'exe di collaudo pubblicato il 2026-09-20
(commit `33328b45`) cambiano la frase della home, che non promette piu' una
password, e spariscono i comandi 2FA e "Visualizza telecamera", che non
funzionavano (Corretto). Il riquadro degli avvisi e' blu Infinitek
(Modificato), e lo STUN interroga solo `stun.infinitek.it` (Sicurezza).
Al telefono si fa leggere al cliente solo l'ID, e il cliente accetta la
finestra che compare. Si installa sopra la versione precedente.

### Modificato
- Proprieta' dei file Windows (exe interno e autoestraente): prodotto "Remotek", societa' "Infinitek S.r.l.", copyright con attribuzione a RustDesk; cartella di estrazione del portable separata da quella di RustDesk.
- Workflow upstream solo ad avvio manuale (nightly senza cron; ci, flutter-ci,
  flutter-tag, fdroid, wf-cliprdr-ci senza trigger automatici).
- I colori del tema vengono da `brand/brand.toml`: accento Blu Infinitek `#1F6BFF`, pulsanti `#2B7FFF`, sfondo del tema chiaro `#EEF3FB` e riquadro della qualita' di connessione `#060A14` dalla palette del sito; bordi e testo secondario restano quelli di RustDesk 1.4.9, piu' leggibili su fondo chiaro.
- Il riquadro degli avvisi della home (invito a installare il programma, installazione di versione precedente, errori di sistema) e' blu Infinitek a tinta piena, al posto del gradiente magenta/salmone di RustDesk: e' l'elemento piu' vistoso della prima schermata che vede il cliente e i suoi colori erano scritti a mano, fuori dal marchio. Il testo bianco dentro il riquadro passa da 3,7:1 e 2,8:1 di contrasto a 4,6:1 su tutta la larghezza, sopra la soglia di leggibilita' WCAG AA; il riquadro resta staccato dal fondo del pannello in tutti e due i temi (4,1:1 sul chiaro, 3,4:1 sullo scuro, sopra il 3:1 che WCAG chiede agli elementi non testuali). Nella stessa schermata restano colori di RustDesk scritti a mano piu' piccoli, che non sono del marchio e non si toccano qui: il grigio delle due iconcine accanto alla password e i colori delle spunte nella finestra che cambia la password.
- Submodule `libs/hbb_common` dal fork `labinfinitek/remotek-hbb-common`.
- Il client si chiama Remotek e nasce gia' configurato: server `remote.infinitek.it` con la sua chiave pubblica, API `https://remote.infinitek.it`; l'aggiornamento automatico verso RustDesk ufficiale e' spento e non riattivabile dalle impostazioni (hbb_common `d7da153`).
- Italiano di default; nel selettore restano italiano e inglese.
- Icone Infinitek al posto di quelle di RustDesk su Windows: exe da scaricare e installato, finestra, barra delle applicazioni, area di notifica, connection manager.
- Voce Disinstalla di Windows (App installate): l'editore e' "Infinitek S.r.l." e non piu' "Remotek", anche dopo l'aggiornamento di un'installazione precedente.
- Dialogo Informazioni: il riquadro del copyright dice "Copyright © 2026 Infinitek S.r.l." seguito dall'attribuzione a RustDesk e a Purslane Tech Pte. Ltd., come le proprieta' dell'exe; tolto lo slogan di RustDesk.

### Aggiunto
- Logo Infinitek nella home: simbolo e scritta nel tema scuro, solo il simbolo nel tema chiaro.
- Dialogo Informazioni: riga "Basato su RustDesk, AGPL-3.0 - sorgenti" con link al repo; privacy e sito puntano a `remotek.infinitek.it` (anche nel dialogo di installazione).
- `SECURITY.md`, `NOTICE`, `REMOTEK.md`, template di pull request.
- Workflow `remotek-controlli.yml` e script `verifica-patch.sh`: a ogni push e PR controllano che il client sia ancora Remotek (nome, server, chiave, API, accesso presidiato, i default di privacy spenti (comprese le due chiavi della registrazione) con il preset dei permessi bloccato, metadati ed editore, link e copyright, lingua, chiave che verifica `custom.txt`, tema, nessuna configurazione dal nome del file, nessuna chiamata automatica ai server RustDesk, il token dell'account fuori dai messaggi con cui si apre una sessione, i permessi spenti di fabbrica che un messaggio di rete non puo' riaccendere, il riquadro degli avvisi della home col colore del marchio, la scheda 2FA e le voci "Visualizza telecamera" che non si mostrano, la frase della home che segue i tre casi dell'accesso presidiato con le sue tre chiavi di lingua, con `allow-logon-screen-password` che resta spenta di fabbrica, lo STUN solo sul server Infinitek), che il changelog citi l'hbb_common a cui punta il submodule, che nessun workflow upstream parta da solo e che ogni file diverso da upstream sia elencato in `REMOTEK.md`.
- Workflow `remotek-build.yml`: build manuale dell'exe Windows x86_64 come artefatto, con attestazione di provenienza; nessuna release pubblica.

### Corretto
- La prima schermata non promette piu' una password che non esiste. Fino all'eseguibile precedente la home diceva "Puoi accedere a questo desktop usando l'ID e la password indicati qui sotto" mentre nel riquadro sotto, al posto della password monouso, c'era un trattino: con l'accettazione a clic la password non serve e non funziona, e il cliente al telefono la cercava. Ora la frase e': "Un tecnico puo' collegarsi a questo computer usando l'ID qui sotto. La connessione parte solo dopo che l'hai accettata." **Cosa dire al cliente adesso:** farsi leggere solo l'ID, e avvisarlo che sul suo schermo comparira' una finestra da accettare, altrimenti non entra nessuno; il trattino al posto della password e' corretto e non e' un guasto, e lo e' anche l'etichetta "Password monouso" che resta sopra il trattino (la si toglie in una correzione a parte, perche' cambia il riquadro e va ricollaudata): non c'e' nessuna password da cercare. **Non e' una scritta fissa:** segue i tre casi dell'impostazione che decide l'accettazione, quindi su un PC a cui un `custom.txt` firmato togliera' quell'accettazione (accesso non presidiato, per ora indisponibile) la frase cambia da sola, senza un eseguibile nuovo: nomina ID e password dove la password e' l'unica via, e dice tutte e due le cose ("se ha la password entra subito, altrimenti accetti tu") dove il PC accetta in tutti e due i modi. **Limite noto:** a servizio fermo la frase dice ancora che un tecnico puo' collegarsi; e' l'imprecisione che aveva anche la frase di prima, e nel pannello di destra resta l'avviso "Service is not running" con il pulsante per riavviarlo. Scritta in italiano e in inglese; le altre lingue del selettore leggono l'inglese.
- I due comandi che non potevano funzionare non si mostrano piu'. **Verifica in due passaggi (2FA)**: l'interruttore in Impostazioni > Sicurezza c'era e non accendeva niente, perche' la 2FA e' spenta nell'eseguibile e non si riaccende; ora la scheda "2FA" non compare. La chiave non e' toccata: sparisce il comando, non la verifica, e in collaudo la prova che la 2FA resta spenta e' `Remotek.exe --option 2fa | more`, che stampa una riga vuota, al posto del clic sulla casella che non c'e' piu'. **"Visualizza telecamera"**: la voce c'era nel menu di ogni scheda PC, nel menu accanto al pulsante Connetti della home e nella barra di una sessione aperta, e apriva una connessione che il PC del cliente rifiutava sempre con un messaggio in inglese non tradotto ("No permission of viewing camera"); ora non compare in nessuno dei tre punti. **Se un giorno la videocamera si riaprisse per un cliente** con un `custom.txt` firmato, la voce torna da sola: il controllo non e' "nascondi sempre", e' "nascondi finche' la chiave `enable-camera` resta bloccata e spenta in questo eseguibile". **Nascoste nei menu, non tolte dal codice**: la sessione videocamera si apre ancora con `Remotek.exe --view-camera <ID>` o con un link `remotek://`, e il rifiuto "No permission of viewing camera" resta cosi' riproducibile in collaudo. **Limite**: quel controllo guarda la configurazione del PC di chi controlla, non quella del PC controllato, che il tecnico non puo' conoscere; siccome ogni Remotek e' lo stesso eseguibile le due coincidono, ma se la videocamera fosse riaperta per un cliente servirebbe un `custom.txt` firmato **anche per il client del tecnico**, con la **sola** chiave `enable-camera` (quello emesso per il cliente gli porterebbe dietro tutte le altre impostazioni di quel cliente), altrimenti a lui la voce resta nascosta. Finche' la videocamera resta bloccata in tutti gli eseguibili non si perde nessuna funzione: oggi i due comandi fallivano comunque.
- Lingua: tolta dal selettore la voce "Predefinita", che seguiva la lingua di Windows: sceglierla, su un Windows francese, tedesco o spagnolo, faceva parlare al client quella lingua. Restano italiano, che vale se non si sceglie nulla, e inglese.
- Installazione su Windows: il pacchetto contiene `Remotek.exe` e non piu' `rustdesk.exe`, cosi' servizio, collegamenti, disinstallazione e "e' installato?" trovano il programma in `C:\Program Files\Remotek`.

### Sicurezza
- Accesso presidiato di default: ogni sessione in entrata va accettata con un clic sul PC controllato; ID e password (monouso o permanente) da soli non bastano piu'. L'impostazione e' bloccata: non si cambia da impostazioni, riga di comando o API. La verifica in due passaggi (2FA) e' spenta, perche' con l'accettazione a clic non aggiunge protezione e il suo codice aprirebbe la sessione senza clic: l'interruttore non ha effetto e da questo eseguibile in poi non compare piu' in Impostazioni > Sicurezza (vedi "Corretto"). L'accesso non presidiato si abilitera' solo per singolo cliente con un `custom.txt` firmato; anche con un `custom.txt` la 2FA resta spenta, in ogni modalita'. L'accettazione a clic la puo' togliere solo un `custom.txt` firmato da Infinitek (riga seguente; hbb_common `d7da153`).
- Quattro funzioni spente di fabbrica e menu Permessi bloccato su "Personalizzato": **rilevamento in rete locale**, **registrazione della sessione**, **modalita' privacy** e **videocamera**. Non le riaccendono le impostazioni, la riga di comando, il servizio ne' una strategia della console; da questo eseguibile in poi nemmeno un messaggio che arriva dalla rete (ultima riga di questa sezione). Gli interruttori in Impostazioni > Sicurezza restano visibili e non si cambiano piu', e i preset "Accesso completo" e "Solo visualizzazione" non si scelgono piu' (con "Accesso completo" il PC tornava a concedere registrazione, modalita' privacy e videocamera). Chi aveva scelto uno dei due preset torna alle singole caselle, con i valori di fabbrica, e chi aveva "Accesso completo" perde anche una cosa che quel preset concedeva senza dirlo: la **modifica remota delle impostazioni** durante la sessione. Il tecnico che apre le Impostazioni o la home del PC controllato le trova coperte dalla maschera grigia di blocco — salvo il caso descritto in fondo all'ultima riga di questa sezione, in cui la maschera non compare; per riaverle basta che sia il cliente a spuntare "Abilita modifica remota configurazione", che e' una casella libera e non una delle sei bloccate. In dettaglio: **rete locale** — il PC non risponde piu' a chi lo cerca sulla rete e non compare nella scheda "Rilevate" di nessun altro: era l'unico caso in cui indirizzo MAC, ID, nome del PC e utente connesso uscivano verso chiunque fosse sulla stessa rete, senza passare dal nostro server; la scansione dal nostro client parte ancora, ma nessun Remotek risponde, quindi la scheda "Rilevate" sara' vuota su una rete di soli Remotek e il messaggio in uscita non porta dati del PC; la porta su cui il PC sta in ascolto resta pero' aperta come in RustDesk, semplicemente non risponde piu' a nessuno. **Registrazione** — il filmato dello schermo del cliente non lo avvia piu' ne' il tecnico dalla sua barra ne' il PC controllato per conto suo; resta solo il clic del cliente sulla finestra di accettazione, per la singola sessione (in fondo a questa riga). Le strade erano due: oltre al permesso di registrazione c'era la registrazione automatica delle sessioni in entrata, che partiva senza passare dai permessi, non accendeva l'icona della telecamera nella finestra di accettazione e si attivava su tutto il parco con una riga di strategia dalla console; ora e' bloccata anche quella. Il prezzo lo paga il cliente che voleva registrare per proprio audit le sessioni che riceve: la casella "Registra automaticamente le sessioni in entrata" in Impostazioni > Registrazione resta visibile e non si cambia piu', e per riaverla serve un `custom.txt` firmato. **Modalita' privacy** — il tecnico non puo' piu' oscurare lo schermo del PC controllato mentre ci lavora. **Videocamera** — la webcam del PC controllato non si apre piu': su un PC aziendale sarebbe videosorveglianza. Non c'e' modo di concederla: la finestra di accettazione non ha un'icona per la webcam. La voce "Visualizza telecamera", che fino all'eseguibile precedente restava nei menu e falliva sempre con un messaggio in inglese non tradotto, da questo eseguibile in poi non compare (vedi "Corretto"). Restano due sole strade per riaverle: per la **singola sessione**, registrazione e modalita' privacy le concede **il cliente e solo lui**, con le due icone della finestra "Connessione" che chiede di accettare (videocamera e rete locale no); per **singolo cliente**, un `custom.txt` firmato da Infinitek e una riga nel DPA, che pero' resta indisponibile finche' non c'e' lo strumento di firma. La **cattura schermata** non e' coperta da nessun default e resta possibile: si governa con la regola interna (solo se serve al ticket, allegata al ticket, 30 giorni). (hbb_common `d7da153`)
- `custom.txt` vale solo se firmato da Infinitek: il client ne verifica la firma con la chiave pubblica Remotek al posto di quella di RustDesk. Da questo eseguibile in poi un `custom.txt` firmato da RustDesk non viene piu' applicato — nessuno ne ha uno e il nostro flusso non li usa — e valgono solo i nostri; un file senza firma valida resta ignorato in silenzio e restano i default del binario. E' il primo passo dell'accesso non presidiato per singolo cliente, che resta indisponibile finche' non c'e' lo strumento di firma. Un `custom.txt` firmato vale pero' su qualunque installazione Remotek, non solo su quella del cliente per cui e' stato emesso: il client ne verifica la firma e nient'altro, non scade e non si revoca; per toglierlo di mezzo servono una chiave nuova e un eseguibile nuovo per tutti. Va trattato come una password: si consegna al cliente e non si lascia in giro.
- Il nome del file non cambia piu' server, chiave, API o relay: un exe rinominato con `host=`, `key=`, `api=` o `relay=` (o con la configurazione codificata in base64 nel nome, anche non firmata) usa comunque il server e la chiave di Remotek, anche come portable. Restano gli usi del nome che non toccano il server: supporto rapido (`-qs`) e `install.exe`.
- Il token dell'account del tecnico non viaggia piu' nei messaggi con cui si apre una sessione. Prima il client del tecnico metteva il token del suo account Remotek in due messaggi diretti al server (`PunchHoleRequest` e `RequestRelay`): quel token non apre solo la rubrica e l'elenco dei PC, apre anche il pannello di amministrazione dell'API, e il secondo dei due messaggi il server lo gira al PC del cliente, cioe' fuori dalle macchine nostre. Ora i due campi partono vuoti, esattamente come li manda un client che non ha fatto login all'API. **Cosa non cambia:** niente di quello che fa il tecnico. Il collegamento fra client e server resta cifrato come prima (il token serve anche a decidere di cifrarlo, e quel pezzo non e' stato toccato); login, rubrica, elenco dei PC, connessione diretta e connessione via relay funzionano come prima; il messaggio di controllo che il client manda solo al nostro server continua a portare il token, perche' quella connessione e' cifrata sempre e non viene girata a nessuno. Nessuna funzione persa: un client senza login all'API manda gia' quei campi vuoti ed e' il caso normale in RustDesk. **Limite:** il programma del server (hbbs) non e' nostro e i suoi sorgenti non stanno nei nostri repo, quindi non abbiamo potuto osservare cosa ne faccia; questa e' una lettura del codice del client, che pero' rende la domanda irrilevante, perche' ora non c'e' piu' niente da inoltrare.
- Un permesso spento di fabbrica non lo riaccende piu' un messaggio che arriva dalla rete. I messaggi con cui si apre una sessione (`PunchHole`, `RequestRelay`, `FetchLocalAddr`) possono portare un elenco di permessi, e RustDesk 1.4.9 lo fa vincere sulle impostazioni del PC controllato: se quell'elenco diceva "concedi", videocamera, registrazione della sessione e modalita' privacy tornavano disponibili senza che il client leggesse nessuna delle sei chiavi bloccate nell'eseguibile, e la finestra di accettazione nasceva con il permesso gia' dato, senza che il cliente avesse toccato le sue icone. Ora, per le chiavi bloccate, conta anche il valore dell'eseguibile: dalla rete un permesso si puo' solo togliere, mai dare. **Cosa non cambia:** per le chiavi non bloccate il comportamento e' quello di RustDesk; il cliente continua a concedere registrazione e modalita' privacy dalle icone della finestra di accettazione, per la singola sessione; un "non concedere" che arriva dal server continua a valere. **Sulla riga delle quattro funzioni spente di fabbrica** (la seconda di questa sezione)**:** l'elenco delle strade che non riaccendono le quattro funzioni ("le impostazioni, la riga di comando, il servizio ne' una strategia della console") non nominava questa, che era l'unica che scavalcava davvero i default; era incompleto ed e' stato corretto insieme a questa riga. **Limite:** il programma del server (hbbs) non e' nostro e i suoi sorgenti non stanno nei nostri repo, quindi non sappiamo se quel campo lo riempia o lo inoltri; questa e' una lettura del codice del client, che pero' rende la domanda irrilevante, perche' ora quel campo non puo' piu' concedere niente. **Un secondo limite, che questa correzione non chiude:** lo stesso elenco di permessi ha un'altra strada, che non passa da qui e puo' dire "concedi la modifica remota della configurazione". Quando lo dice, durante la sessione le Impostazioni e la home del PC controllato non si coprono piu' con la maschera grigia di blocco di cui parla quella stessa riga. Nessuna delle quattro funzioni spente di fabbrica si riaccende da li' — quelle sei chiavi restano non scrivibili, e il cliente resta l'unico a poter concedere registrazione e modalita' privacy — ma una protezione che quella riga da' per sempre attiva non lo e' sempre; si chiude, se si chiude, in una correzione a parte.
- L'indirizzo IP pubblico del PC non va piu' a Google, Cloudflare e Nextcloud. Per scoprire il proprio indirizzo pubblico (serve alla connessione diretta fra i due PC) il client interrogava tre server STUN pubblici quando si apre una sessione, dal PC del tecnico e da quello del cliente; ora interroga solo `stun.infinitek.it`, sul server Remotek. Se quel server non risponde la connessione diretta puo' non riuscire e la sessione passa dal relay, come gia' succede dietro reti che non la permettono. Nell'informativa e nella SBOM i tre fornitori di STUN escono con questo eseguibile.
