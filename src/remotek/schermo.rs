//! Lo schermo dell'agente AI sul PC (ADR-0039, fase B).
//!
//! `remotek-cli schermo` apre una sessione di controllo normale (nessuna
//! `union` nel login) col lasciapassare di schermo in `os_login.password`
//! (`lasciapassare::togli`). Sul PC il login decide con [`login_controllo`]:
//! senza lasciapassare la sessione e' quella di upstream, con un
//! lasciapassare valido di schermo e' dell'agente, con qualunque altro si
//! rifiuta ([`RIFIUTO_LOGIN`]): un agente non appare mai al cliente come un
//! tecnico qualunque. Il cliente vede nella finestra del connection manager
//! chi chiede lo schermo e per quanto (`scelta_terminale::testo_schermo`).
//!
//! All'autorizzazione la connessione tiene uno [`SchermoPc`]: la durata si
//! conta da li', e allo scadere il PC chiude con [`MOTIVO_DURATA`], che il CLI
//! riconosce. Alla chiusura il servizio scrive una riga INFO con agente,
//! tecnico, inizio, fine, motivo e gli eventi di mouse e tastiera ricevuti e
//! scartati (ogni movimento, ogni pressione e rilascio, non le azioni del
//! pilota), e gli elenchi degli elementi chiesti (src/remotek/elementi.rs):
//! mai i tasti ne' il testo.
//!
//! Un login di controllo ripetuto prima del clic si rifiuta se il primo o il
//! nuovo porta un lasciapassare ([`rifiuta_login_ripetuto`]): il cliente
//! deve accettare la stessa sessione che ha visto nella finestra.
//!
//! Cosa passa: dal controllante solo cio' che [`entrata_ammessa`] elenca
//! (video e i suoi messaggi di servizio, mouse, tastiera, chat, scelta del
//! monitor, `Misc.PluginRequest`, chiusura, latenza), dai servizi del PC al
//! controllante solo cio' che [`uscita_ammessa`] elenca; le opzioni solo coi
//! campi e i valori di [`opzioni_ammesse`]. Un messaggio nuovo di upstream
//! resta fuori finche' non lo si aggiunge qui. Appunti, file, audio, riavvio,
//! registrazione, blocco dell'input e modalita' privacy sono spenti dal login
//! ([`PERMESSI_SPENTI`]) e restano spenti anche se il cliente li riaccende
//! dalla scheda ([`permesso_negato`]). Limite: il PC rimanda al CM il
//! permesso spento, ma il CM (src/ui_cm_interface.rs) riporta indietro
//! l'interruttore solo per la modalita' privacy; per gli altri la scheda puo'
//! mostrarlo acceso mentre il permesso e' spento.
//!
//! Con la schermata di blocco, prima dell'accesso o sul desktop sicuro (UAC)
//! il PC scarta mouse e tastiera della connessione ([`leggi_blocco`], su
//! Windows con src/remotek/blocco.rs; riletto al massimo ogni
//! [`OGNI_LETTURA`]; nel dubbio bloccato) e lo dice al CLI con
//! `remotek.schermo` (src/remotek/richieste.rs), solo al cambiamento.

use super::lasciapassare::{self, Capacita, Valido};
use hbb_common::{
    chrono, log,
    message_proto::{message, misc, option_message::BoolOption, Message, OptionMessage},
    ResultType,
};
use std::time::{Duration, Instant};

/// Il motivo della chiusura allo scadere della durata, per il controllante:
/// `remotek-cli schermo` esce col suo codice quando lo riceve.
pub const MOTIVO_DURATA: &str =
    "sessione dell'agente chiusa dal PC: finita la durata del lasciapassare di schermo";

/// Il testo del rifiuto del login, per il controllante.
pub const RIFIUTO_LOGIN: &str = "schermo rifiutato: lasciapassare di schermo non valido";

/// Il login di una sessione di controllo normale sul PC.
#[derive(Debug, PartialEq)]
pub enum LoginControllo {
    /// Senza lasciapassare: la sessione di upstream, com'e'.
    Normale,
    /// Lo schermo dell'agente col suo lasciapassare valido.
    Schermo(Valido),
    /// Un lasciapassare non valido o non di schermo: rifiutato, mai upstream.
    Rifiuto,
}

/// Decide il login di controllo: `lasciapassare` e' quello tolto dal login
/// (`lasciapassare::togli`), `verifica` la verifica
/// (`lasciapassare::verifica_login`).
pub fn login_controllo(
    lasciapassare: Option<String>,
    verifica: impl FnOnce(&str) -> Option<Valido>,
) -> LoginControllo {
    let Some(l) = lasciapassare else {
        return LoginControllo::Normale;
    };
    match verifica(&l) {
        Some(v) if lasciapassare::schermo(Some(&v)) => LoginControllo::Schermo(v),
        _ => LoginControllo::Rifiuto,
    }
}

/// Un login di controllo ripetuto prima dell'autorizzazione (`primo_login`
/// falso) si rifiuta se il primo login della connessione o questo portano un
/// lasciapassare: col primo il cliente ha visto la richiesta dell'agente e il
/// clic autorizzerebbe una sessione senza durata ne' riga finale; con questo
/// soltanto (scartato da `lasciapassare::solo_al_primo_login`) l'agente
/// entrerebbe come un tecnico. I login ripetuti senza lasciapassare (i
/// tecnici con la password sbagliata e poi giusta) restano come oggi.
pub fn rifiuta_login_ripetuto(
    primo_login: bool,
    lasciapassare_al_primo: bool,
    lasciapassare_ora: bool,
) -> bool {
    !primo_login && (lasciapassare_al_primo || lasciapassare_ora)
}

/// Il login che porta il lasciapassare di schermo dal CLI: una sessione di
/// controllo col lasciapassare di `remotek-cli schermo`; il client grafico
/// non lo ha mai (src/client.rs, `handle_hash`).
pub fn login_dello_schermo(lc: &crate::client::LoginConfigHandler) -> bool {
    lc.conn_type == hbb_common::rendezvous_proto::ConnType::DEFAULT_CONN
        && !lc.remotek_lasciapassare.is_empty()
}

/// Lo schermo dell'agente autorizzato sul PC, dal lasciapassare verificato.
#[derive(Debug, Clone)]
pub struct SchermoPc {
    pub agente: String,
    pub tecnico: String,
    pub durata: Duration,
    /// L'autorizzazione: la durata si conta da qui.
    pub inizio: Instant,
    inizio_ora: chrono::DateTime<chrono::Local>,
    /// Eventi di mouse e tastiera ricevuti, e quanti il PC non ha eseguito.
    pub eventi: u64,
    pub scartati: u64,
    /// Gli elenchi degli elementi chiesti (src/remotek/elementi/pc.rs).
    pub elementi: u64,
    /// L'ultima lettura del blocco dell'input (vero: bloccato) e quando.
    letto: Option<(Instant, bool)>,
    /// L'ultima lettura e' fallita: la riga di warn solo al primo errore.
    in_errore: bool,
    /// L'ultimo stato detto al CLI; all'inizio libero.
    detto: bool,
}

/// Ogni quanto, al massimo, il PC rilegge se l'input e' bloccato.
pub const OGNI_LETTURA: Duration = Duration::from_millis(500);

/// I permessi della connessione che lo schermo dell'agente non ha mai, in
/// quest'ordine: appunti, audio, file, riavvio, registrazione, blocco
/// dell'input, modalita' privacy (src/server/connection.rs, nel login).
pub const PERMESSI_SPENTI: [&str; 7] = [
    "clipboard",
    "audio",
    "file",
    "restart",
    "recording",
    "block_input",
    "privacy_mode",
];

/// Il cliente riaccende dalla scheda uno dei [`PERMESSI_SPENTI`] di uno
/// schermo dell'agente: il permesso resta spento (l'interruttore della scheda
/// torna indietro solo per la modalita' privacy). Spegnerli, e la tastiera,
/// si'.
pub fn permesso_negato(schermo: bool, nome: &str, acceso: bool) -> bool {
    schermo && acceso && PERMESSI_SPENTI.contains(&nome)
}

/// Lo schermo della connessione all'autorizzazione: solo col lasciapassare
/// valido di schermo.
pub fn del_lasciapassare(valido: Option<&Valido>) -> Option<SchermoPc> {
    let v = valido?;
    let Capacita::Schermo { durata } = v.capacita else {
        return None;
    };
    Some(SchermoPc {
        agente: v.agente.clone(),
        tecnico: v.tecnico.clone(),
        durata: Duration::from_secs(u64::from(durata)),
        inizio: Instant::now(),
        inizio_ora: chrono::Local::now(),
        eventi: 0,
        scartati: 0,
        elementi: 0,
        letto: None,
        in_errore: false,
        detto: false,
    })
}

impl SchermoPc {
    /// La durata e' finita a `adesso`.
    pub fn scaduto(&self, adesso: Instant) -> bool {
        adesso.saturating_duration_since(self.inizio) >= self.durata
    }

    /// L'input e' bloccato a `adesso`: rilegge con `leggi` solo se l'ultima
    /// lettura ha almeno [`OGNI_LETTURA`]; un errore della lettura vale
    /// bloccato. Col secondo valore, lo stato da dire al CLI se e' cambiato
    /// da quello detto (all'inizio libero).
    pub fn aggiorna(
        &mut self,
        adesso: Instant,
        leggi: impl FnOnce() -> ResultType<bool>,
    ) -> (bool, Option<bool>) {
        let bloccato = match self.letto {
            Some((quando, b)) if adesso.saturating_duration_since(quando) < OGNI_LETTURA => b,
            _ => {
                let b = match leggi() {
                    Ok(b) => {
                        self.in_errore = false;
                        b
                    }
                    Err(e) => {
                        if !self.in_errore {
                            log::warn!(
                                "schermo dell'agente: blocco non leggibile ({}): input scartato",
                                e
                            );
                        }
                        self.in_errore = true;
                        true
                    }
                };
                self.letto = Some((adesso, b));
                b
            }
        };
        let annuncio = (bloccato != self.detto).then(|| {
            self.detto = bloccato;
            bloccato
        });
        (bloccato, annuncio)
    }

    /// Un evento di mouse o tastiera ricevuto a `adesso`: passa solo con
    /// l'input libero ([`SchermoPc::aggiorna`]). Conta come scartato se non
    /// passa o se il PC non lo esegue comunque (`eseguibile` falso: la
    /// tastiera spenta dal cliente).
    pub fn evento(
        &mut self,
        adesso: Instant,
        eseguibile: bool,
        leggi: impl FnOnce() -> ResultType<bool>,
    ) -> (bool, Option<bool>) {
        let (bloccato, annuncio) = self.aggiorna(adesso, leggi);
        self.eventi += 1;
        if bloccato || !eseguibile {
            self.scartati += 1;
        }
        (!bloccato, annuncio)
    }

    /// La riga INFO della chiusura: niente tasti ne' testo, solo i conti.
    pub fn riga_finale(
        &self,
        controllante: &str,
        fine: chrono::DateTime<chrono::Local>,
        motivo: &str,
    ) -> String {
        format!(
            "schermo dell'agente chiuso: agente {}, tecnico {}, controllante {}, inizio {}, fine {}, motivo: {}, eventi di mouse e tastiera {}, scartati {}, elenchi degli elementi {}",
            self.agente,
            self.tecnico,
            controllante,
            self.inizio_ora.format("%Y-%m-%d %H:%M:%S"),
            fine.format("%Y-%m-%d %H:%M:%S"),
            motivo,
            self.eventi,
            self.scartati,
            self.elementi
        )
    }
}

/// Il PC e' alla schermata di blocco, prima dell'accesso o sul desktop
/// sicuro (UAC): l'input dell'agente non passa. Su Windows la lettura e la
/// decisione di src/remotek/blocco.rs, dove ogni cosa illeggibile vale
/// bloccato; altrove `is_prelogin` e `is_locked` di upstream (lo schermo
/// dell'agente e' solo per Windows; queste servono ai test e ai build Linux).
pub fn leggi_blocco() -> ResultType<bool> {
    #[cfg(target_os = "windows")]
    return Ok(super::blocco::bloccato(&super::blocco::leggi()));
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    return Ok(crate::platform::is_prelogin() || crate::platform::is_locked());
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    Ok(false)
}

/// Dal controllante dello schermo dell'agente passa solo questo; il resto si
/// scarta come fuori ambito (`authorized_scope_violation` di
/// src/server/connection.rs).
pub fn entrata_ammessa(msg: &Message) -> bool {
    match msg.union.as_ref() {
        Some(message::Union::LoginRequest(_))
        | Some(message::Union::TestDelay(_))
        | Some(message::Union::MouseEvent(_))
        | Some(message::Union::PointerDeviceEvent(_))
        | Some(message::Union::KeyEvent(_)) => true,
        Some(message::Union::Misc(m)) => match m.union.as_ref() {
            Some(misc::Union::ChatMessage(_))
            | Some(misc::Union::CloseReason(_))
            | Some(misc::Union::SwitchDisplay(_))
            | Some(misc::Union::CaptureDisplays(_))
            | Some(misc::Union::RefreshVideo(_))
            | Some(misc::Union::RefreshVideoDisplay(_))
            | Some(misc::Union::VideoReceived(_))
            | Some(misc::Union::AutoAdjustFps(_))
            | Some(misc::Union::MessageQuery(_))
            | Some(misc::Union::PluginRequest(_)) => true,
            Some(misc::Union::Option(o)) => opzioni_ammesse(o) == *o,
            _ => false,
        },
        _ => false,
    }
}

/// Dai servizi del PC (video, cursore, monitor) al controllante dello
/// schermo dell'agente passa solo questo: niente audio, appunti, file.
pub fn uscita_ammessa(msg: &Message) -> bool {
    match msg.union.as_ref() {
        Some(message::Union::VideoFrame(_))
        | Some(message::Union::CursorData(_))
        | Some(message::Union::CursorPosition(_))
        | Some(message::Union::CursorId(_))
        | Some(message::Union::PeerInfo(_))
        | Some(message::Union::TestDelay(_)) => true,
        Some(message::Union::Misc(m)) => matches!(
            m.union.as_ref(),
            Some(misc::Union::SwitchDisplay(_))
                | Some(misc::Union::CloseReason(_))
                | Some(misc::Union::ChatMessage(_))
                | Some(misc::Union::PluginRequest(_))
                // Non va al controllante: il PC chiude la connessione.
                | Some(misc::Union::StopService(_))
        ),
        _ => false,
    }
}

/// La stampa remota (`ipc::Data::PrinterData` in src/server/connection.rs):
/// verso lo schermo dell'agente non parte niente, ne' il lavoro di stampa (un
/// `FileAction`) ne' l'avviso che la stampa non e' permessa (un
/// `MessageBox`), che [`uscita_ammessa`] escluderebbe comunque; senza schermo
/// come upstream. Oggi la stampa remota e' spenta
/// (`stampante::servizio()`), ma il filtro non dipende da questo.
pub fn stampa_ammessa(schermo: bool) -> bool {
    !schermo
}

/// Le opzioni dello schermo dell'agente: qualita' del video, decodifiche,
/// cursore e tastiera come le chiede il controllante; audio e appunti solo
/// spenti; file, modalita' privacy, blocco dell'input e blocco a fine
/// sessione solo spenti. Ogni altro campo resta fuori.
pub fn opzioni_ammesse(o: &OptionMessage) -> OptionMessage {
    let solo = |v: hbb_common::protobuf::EnumOrUnknown<BoolOption>, ammesso: BoolOption| {
        if v.enum_value() == Ok(ammesso) {
            v
        } else {
            BoolOption::NotSet.into()
        }
    };
    OptionMessage {
        image_quality: o.image_quality,
        custom_image_quality: o.custom_image_quality,
        custom_fps: o.custom_fps,
        supported_decoding: o.supported_decoding.clone(),
        show_remote_cursor: o.show_remote_cursor,
        follow_remote_cursor: o.follow_remote_cursor,
        follow_remote_window: o.follow_remote_window,
        disable_keyboard: o.disable_keyboard,
        disable_audio: solo(o.disable_audio, BoolOption::Yes),
        disable_clipboard: solo(o.disable_clipboard, BoolOption::Yes),
        enable_file_transfer: solo(o.enable_file_transfer, BoolOption::No),
        privacy_mode: solo(o.privacy_mode, BoolOption::No),
        block_input: solo(o.block_input, BoolOption::No),
        lock_after_session_end: solo(o.lock_after_session_end, BoolOption::No),
        ..Default::default()
    }
}

/// La riga INFO alla chiusura della connessione (`on_close` di
/// src/server/connection.rs), se e' dell'agente.
pub fn registra_fine(schermo: Option<&SchermoPc>, controllante: &str, motivo: &str) {
    if let Some(s) = schermo {
        log::info!(
            "{}",
            s.riga_finale(controllante, chrono::Local::now(), motivo)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remotek::lasciapassare::Modo;

    fn valido(capacita: Capacita) -> Valido {
        Valido {
            agente: "agente-mario".into(),
            tecnico: "mario".into(),
            nonce: "n".into(),
            modo: Modo::Utente,
            capacita,
        }
    }

    #[test]
    fn il_login_di_controllo() {
        // Senza lasciapassare: upstream, senza nemmeno verificare.
        assert_eq!(
            login_controllo(None, |_| panic!("verificato")),
            LoginControllo::Normale
        );
        let schermo = valido(Capacita::Schermo { durata: 600 });
        assert_eq!(
            login_controllo(Some("l".into()), |_| Some(schermo.clone())),
            LoginControllo::Schermo(schermo)
        );
        // Non valido, o valido ma di un'altra capacita': rifiutato.
        assert_eq!(
            login_controllo(Some("l".into()), |_| None),
            LoginControllo::Rifiuto
        );
        for altra in [
            Capacita::Terminale,
            Capacita::Exec,
            Capacita::Tunnel {
                porte: vec![22],
                durata: 600,
            },
        ] {
            assert_eq!(
                login_controllo(Some("l".into()), |_| Some(valido(altra))),
                LoginControllo::Rifiuto
            );
        }
    }

    #[test]
    fn la_durata_si_conta_dall_autorizzazione() {
        assert!(del_lasciapassare(None).is_none());
        assert!(del_lasciapassare(Some(&valido(Capacita::Exec))).is_none());
        let s = del_lasciapassare(Some(&valido(Capacita::Schermo { durata: 60 }))).unwrap();
        assert_eq!(s.durata, Duration::from_secs(60));
        assert!(!s.scaduto(s.inizio));
        assert!(!s.scaduto(s.inizio + Duration::from_secs(59)));
        assert!(s.scaduto(s.inizio + Duration::from_secs(60)));
    }

    #[test]
    fn la_riga_finale_ha_solo_i_conti() {
        let mut s = del_lasciapassare(Some(&valido(Capacita::Schermo { durata: 60 }))).unwrap();
        let ora = s.inizio;
        s.evento(ora, true, || Ok(false));
        // La tastiera spenta dal cliente: ricevuto, non eseguito.
        s.evento(ora, false, || Ok(false));
        s.evento(ora, true, || Ok(false));
        assert_eq!((s.eventi, s.scartati), (3, 1));
        s.elementi = 2;
        let fine = s.inizio_ora + chrono::Duration::seconds(75);
        let riga = s.riga_finale("123", fine, MOTIVO_DURATA);
        assert!(riga.starts_with(
            "schermo dell'agente chiuso: agente agente-mario, tecnico mario, controllante 123, inizio "
        ));
        assert!(riga.ends_with(&format!(
            ", fine {}, motivo: {}, eventi di mouse e tastiera 3, scartati 1, elenchi degli elementi 2",
            fine.format("%Y-%m-%d %H:%M:%S"),
            MOTIVO_DURATA
        )));
    }

    #[test]
    fn il_login_di_controllo_ripetuto() {
        // Il primo login decide come sempre.
        for (prima, ora) in [(false, false), (true, true)] {
            assert!(!rifiuta_login_ripetuto(true, prima, ora));
        }
        // Ripetuto: primo con / secondo senza, primo senza / secondo con,
        // tutti e due con: rifiutato; tutti e due senza (il tecnico che
        // corregge la password): come oggi.
        assert!(rifiuta_login_ripetuto(false, true, false));
        assert!(rifiuta_login_ripetuto(false, false, true));
        assert!(rifiuta_login_ripetuto(false, true, true));
        assert!(!rifiuta_login_ripetuto(false, false, false));
    }

    use hbb_common::{
        anyhow::anyhow,
        message_proto::{
            ChatMessage, Clipboard, FileAction, KeyEvent, Misc, MouseEvent, SupportedDecoding,
            TerminalAction, VideoFrame,
        },
    };

    #[test]
    fn bloccato_e_libero_solo_al_cambiamento_e_chiuso_nel_dubbio() {
        let mut s = del_lasciapassare(Some(&valido(Capacita::Schermo { durata: 600 }))).unwrap();
        let t = s.inizio;
        let ms = Duration::from_millis;
        // Libero all'inizio: niente da dire.
        assert_eq!(s.evento(t, true, || Ok(false)), (true, None));
        // Entro 500 ms non si rilegge: la lettura non viene chiamata.
        assert_eq!(
            s.evento(t + ms(499), true, || panic!("riletto")),
            (true, None)
        );
        // Bloccato: scartato, detto una volta sola.
        assert_eq!(
            s.evento(t + ms(500), true, || Ok(true)),
            (false, Some(true))
        );
        assert_eq!(
            s.evento(t + ms(600), true, || panic!("riletto")),
            (false, None)
        );
        assert_eq!(s.aggiorna(t + ms(1000), || Ok(true)), (true, None));
        // Libero di nuovo: detto al cambiamento.
        assert_eq!(s.aggiorna(t + ms(1500), || Ok(false)), (false, Some(false)));
        assert_eq!(s.evento(t + ms(1600), true, || Ok(true)), (true, None));
        // Un errore della lettura vale bloccato.
        assert_eq!(
            s.evento(t + ms(2000), true, || Err(anyhow!("x"))),
            (false, Some(true))
        );
        assert_eq!(s.aggiorna(t + ms(2500), || Err(anyhow!("x"))), (true, None));
        assert_eq!(s.aggiorna(t + ms(3000), || Ok(false)), (false, Some(false)));
        assert_eq!((s.eventi, s.scartati), (6, 3));
    }

    fn misc(f: impl FnOnce(&mut Misc)) -> Message {
        let mut m = Misc::new();
        f(&mut m);
        let mut msg = Message::new();
        msg.set_misc(m);
        msg
    }

    #[test]
    fn dal_controllante_solo_cio_che_e_ammesso() {
        let mut ammessi = vec![
            Message::new(),
            misc(|m| m.set_chat_message(ChatMessage::new())),
            misc(|m| m.set_close_reason("x".into())),
            misc(|m| m.set_refresh_video(true)),
            misc(|m| m.set_video_received(true)),
            misc(|m| m.set_plugin_request(Default::default())),
            misc(|m| m.set_switch_display(Default::default())),
            misc(|m| m.set_capture_displays(Default::default())),
            misc(|m| m.set_message_query(Default::default())),
            misc(|m| m.set_option(OptionMessage::new())),
        ];
        ammessi[0].set_mouse_event(MouseEvent::new());
        let mut tasto = Message::new();
        tasto.set_key_event(KeyEvent::new());
        ammessi.push(tasto);
        let mut latenza = Message::new();
        latenza.set_test_delay(Default::default());
        ammessi.push(latenza);
        for m in &ammessi {
            assert!(entrata_ammessa(m), "{m:?}");
        }
        let mut fuori = vec![
            misc(|m| m.set_toggle_privacy_mode(Default::default())),
            misc(|m| m.set_restart_remote_device(true)),
            misc(|m| m.set_switch_sides_request(Default::default())),
            misc(|m| m.set_client_record_status(true)),
            misc(|m| m.set_change_display_resolution(Default::default())),
            misc(|m| m.set_toggle_virtual_display(Default::default())),
            misc(|m| m.set_elevation_request(Default::default())),
            misc(|_| {}),
        ];
        for f in [
            |m: &mut Message| m.set_clipboard(Clipboard::new()),
            |m: &mut Message| m.set_multi_clipboards(Default::default()),
            |m: &mut Message| m.set_file_action(FileAction::new()),
            |m: &mut Message| m.set_audio_frame(Default::default()),
            |m: &mut Message| m.set_voice_call_request(Default::default()),
            |m: &mut Message| m.set_terminal_action(TerminalAction::new()),
            |m: &mut Message| m.set_screenshot_request(Default::default()),
            |m: &mut Message| m.set_cliprdr(Default::default()),
        ] {
            let mut m = Message::new();
            f(&mut m);
            fuori.push(m);
        }
        fuori.push(Message::new());
        for m in &fuori {
            assert!(!entrata_ammessa(m), "{m:?}");
        }
        // Le opzioni: video e cursore si', audio e appunti solo spenti.
        let mut o = OptionMessage::new();
        o.custom_fps = 30;
        o.supported_decoding = Some(SupportedDecoding::new()).into();
        o.show_remote_cursor = BoolOption::Yes.into();
        o.disable_audio = BoolOption::Yes.into();
        o.privacy_mode = BoolOption::No.into();
        assert!(entrata_ammessa(&misc(|m| m.set_option(o.clone()))));
        for f in [
            |o: &mut OptionMessage| o.disable_audio = BoolOption::No.into(),
            |o: &mut OptionMessage| o.disable_clipboard = BoolOption::No.into(),
            |o: &mut OptionMessage| o.enable_file_transfer = BoolOption::Yes.into(),
            |o: &mut OptionMessage| o.privacy_mode = BoolOption::Yes.into(),
            |o: &mut OptionMessage| o.block_input = BoolOption::Yes.into(),
            |o: &mut OptionMessage| o.lock_after_session_end = BoolOption::Yes.into(),
            |o: &mut OptionMessage| o.terminal_persistent = BoolOption::Yes.into(),
            |o: &mut OptionMessage| o.show_my_cursor = BoolOption::Yes.into(),
            |o: &mut OptionMessage| o.disable_camera = BoolOption::No.into(),
        ] {
            let mut fuori = o.clone();
            f(&mut fuori);
            assert!(
                !entrata_ammessa(&misc(|m| m.set_option(fuori.clone()))),
                "{fuori:?}"
            );
            // Nel login il campo si toglie, il resto resta.
            let filtrate = opzioni_ammesse(&fuori);
            assert!(entrata_ammessa(&misc(|m| m.set_option(filtrate.clone()))));
            assert_eq!(
                (filtrate.custom_fps, filtrate.show_remote_cursor),
                (30, o.show_remote_cursor)
            );
            assert_eq!(filtrate.supported_decoding, o.supported_decoding);
        }
    }

    #[test]
    fn verso_il_controllante_solo_cio_che_e_ammesso() {
        let mut video = Message::new();
        video.set_video_frame(VideoFrame::new());
        let mut cursore = Message::new();
        cursore.set_cursor_position(Default::default());
        for m in [
            video,
            cursore,
            misc(|m| m.set_switch_display(Default::default())),
            misc(|m| m.set_plugin_request(Default::default())),
            misc(|m| m.set_stop_service(true)),
        ] {
            assert!(uscita_ammessa(&m), "{m:?}");
        }
        let mut audio = Message::new();
        audio.set_audio_frame(Default::default());
        let mut appunti = Message::new();
        appunti.set_multi_clipboards(Default::default());
        let mut file = Message::new();
        file.set_cliprdr(Default::default());
        // La stampa remota: il lavoro e l'avviso.
        let mut stampa = Message::new();
        stampa.set_file_action(Default::default());
        let mut avviso = Message::new();
        avviso.set_message_box(Default::default());
        for m in [
            audio,
            appunti,
            file,
            stampa,
            avviso,
            misc(|m| m.set_audio_format(Default::default())),
            misc(|m| m.set_back_notification(Default::default())),
            misc(|m| m.set_uac(true)),
            Message::new(),
        ] {
            assert!(!uscita_ammessa(&m), "{m:?}");
        }
    }

    #[test]
    fn verso_lo_schermo_niente_stampa_remota() {
        assert!(!stampa_ammessa(true));
        assert!(stampa_ammessa(false));
    }

    #[test]
    fn i_permessi_spenti_restano_spenti() {
        for nome in PERMESSI_SPENTI {
            assert!(permesso_negato(true, nome, true));
            assert!(!permesso_negato(true, nome, false));
            assert!(!permesso_negato(false, nome, true));
        }
        // La tastiera la spegne e la riaccende il cliente.
        assert!(!permesso_negato(true, "keyboard", true));
        assert!(!permesso_negato(true, "keyboard", false));
    }
}
