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
//! pilota): mai i tasti ne' il testo.
//!
//! Un login di controllo ripetuto prima del clic si rifiuta se il primo o il
//! nuovo porta un lasciapassare ([`rifiuta_login_ripetuto`]): il cliente
//! deve accettare la stessa sessione che ha visto nella finestra.

use super::lasciapassare::{self, Capacita, Valido};
use hbb_common::{chrono, log};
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
    })
}

impl SchermoPc {
    /// La durata e' finita a `adesso`.
    pub fn scaduto(&self, adesso: Instant) -> bool {
        adesso.saturating_duration_since(self.inizio) >= self.durata
    }

    /// Un evento di mouse o tastiera ricevuto; `eseguito` falso: scartato.
    pub fn evento(&mut self, eseguito: bool) {
        self.eventi += 1;
        if !eseguito {
            self.scartati += 1;
        }
    }

    /// La riga INFO della chiusura: niente tasti ne' testo, solo i conti.
    pub fn riga_finale(
        &self,
        controllante: &str,
        fine: chrono::DateTime<chrono::Local>,
        motivo: &str,
    ) -> String {
        format!(
            "schermo dell'agente chiuso: agente {}, tecnico {}, controllante {}, inizio {}, fine {}, motivo: {}, eventi di mouse e tastiera {}, scartati {}",
            self.agente,
            self.tecnico,
            controllante,
            self.inizio_ora.format("%Y-%m-%d %H:%M:%S"),
            fine.format("%Y-%m-%d %H:%M:%S"),
            motivo,
            self.eventi,
            self.scartati
        )
    }
}

/// Conta un evento di mouse o tastiera della connessione, se e' dell'agente
/// (src/server/connection.rs).
pub fn conta(eseguito: bool, schermo: &mut Option<SchermoPc>) {
    if let Some(s) = schermo {
        s.evento(eseguito);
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
        let mut schermo = del_lasciapassare(Some(&valido(Capacita::Schermo { durata: 60 })));
        conta(true, &mut schermo);
        conta(false, &mut schermo);
        conta(true, &mut schermo);
        let mut nessuno = None;
        conta(true, &mut nessuno);
        let s = schermo.unwrap();
        assert_eq!((s.eventi, s.scartati), (3, 1));
        let fine = s.inizio_ora + chrono::Duration::seconds(75);
        let riga = s.riga_finale("123", fine, MOTIVO_DURATA);
        assert!(riga.starts_with(
            "schermo dell'agente chiuso: agente agente-mario, tecnico mario, controllante 123, inizio "
        ));
        assert!(riga.ends_with(&format!(
            ", fine {}, motivo: {}, eventi di mouse e tastiera 3, scartati 1",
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
}
