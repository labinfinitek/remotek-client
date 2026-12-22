//! Sul PC, la richiesta `remotek.elementi` dal controllante (ADR-0039, fase
//! B): si risponde solo allo schermo dell'agente, cioe' a una connessione
//! autorizzata con un lasciapassare di schermo valido (`SchermoPc`); su
//! ogni altra il messaggio si ignora con una riga di warn. La lettura non
//! blocca il ciclo della connessione: la risposta arriva dopo, per il canale
//! dei servizi (`invia`).

use super::{leggi_richiesta, Risposta, ID};
use crate::remotek::{richieste, schermo::SchermoPc};
use hbb_common::{log, message_proto::Message};
use std::time::Instant;

/// Il numero della richiesta se questa connessione puo' avere l'elenco (e la
/// conta per la riga finale dello schermo); `None` si ignora.
pub fn ammessa(
    contenuto: &[u8],
    schermo: Option<&mut SchermoPc>,
    controllante: &str,
) -> Option<u64> {
    let Some(s) = schermo.filter(|s| !s.scaduto(Instant::now())) else {
        log::warn!(
            "elenco degli elementi chiesto da {} senza lasciapassare di schermo valido: ignorato",
            controllante
        );
        return None;
    };
    match leggi_richiesta(contenuto) {
        Ok(n) => {
            s.elementi += 1;
            Some(n)
        }
        Err(e) => {
            log::warn!(
                "elenco degli elementi chiesto da {}: {}: ignorato",
                controllante,
                e
            );
            None
        }
    }
}

/// Il messaggio della risposta per il controllante.
pub fn messaggio(r: &Risposta) -> Option<Message> {
    match r.in_json() {
        Ok(json) => Some(richieste::messaggio(ID, json)),
        Err(e) => {
            log::warn!("elenco degli elementi {}: {}", r.n, e);
            None
        }
    }
}

/// Legge l'elenco `n` e lo passa a `invia` quando c'e': su Windows dal
/// thread delle letture (`uia`), altrove subito `non_disponibile` (il PC
/// non dichiara l'elenco e il CLI non lo chiede).
pub fn leggi(n: u64, invia: impl FnOnce(Message) + Send + 'static) {
    let consegna = move |r: Risposta| {
        if let Some(m) = messaggio(&r) {
            invia(m);
        }
    };
    #[cfg(windows)]
    super::uia::rispondi(n, consegna);
    #[cfg(not(windows))]
    consegna(Risposta::errore(n, "non_disponibile"));
}

#[cfg(test)]
mod tests {
    use super::super::richiesta;
    use super::*;
    use crate::remotek::lasciapassare::{Capacita, Modo, Valido};
    use crate::remotek::schermo::del_lasciapassare;

    fn schermo(durata: u32) -> SchermoPc {
        let v = Valido {
            agente: "agente-mario".into(),
            tecnico: "mario".into(),
            nonce: "n".into(),
            modo: Modo::Utente,
            capacita: Capacita::Schermo { durata },
        };
        del_lasciapassare(Some(&v)).unwrap()
    }

    #[test]
    fn solo_lo_schermo_dell_agente_e_conta() {
        assert_eq!(ammessa(&richiesta(3), None, "1"), None);
        let mut s = schermo(60);
        assert_eq!(ammessa(&richiesta(3), Some(&mut s), "1"), Some(3));
        assert_eq!(ammessa(b"non json", Some(&mut s), "1"), None);
        assert_eq!(ammessa(br#"{"v":2,"n":4}"#, Some(&mut s), "1"), None);
        assert_eq!(ammessa(&richiesta(5), Some(&mut s), "1"), Some(5));
        assert_eq!(s.elementi, 2);
        // A durata finita, niente.
        let mut finito = schermo(0);
        assert_eq!(ammessa(&richiesta(1), Some(&mut finito), "1"), None);
        assert_eq!(finito.elementi, 0);
    }

    #[test]
    fn la_risposta_viaggia_nella_richiesta_nostra() {
        let (tx, rx) = std::sync::mpsc::channel();
        leggi(9, move |m| tx.send(m).unwrap());
        let m = rx.try_recv().unwrap();
        let p = m.misc().plugin_request();
        assert_eq!(p.id, ID);
        assert!(richieste::nostra(&p.id));
        let r = super::super::dal_pc(&p.content).unwrap();
        assert_eq!(r, Risposta::errore(9, "non_disponibile"));
    }
}
