//! Le richieste Remotek fra PC e controllante in `Misc.PluginRequest`
//! (ADR-0039, fase B).
//!
//! I rami `PluginRequest` di upstream (src/server/connection.rs,
//! src/client/io_loop.rs) stanno dietro la feature `plugin_framework`,
//! spenta nei nostri build. I nostri rami, separati e prima di quelli,
//! prendono solo gli `id` che iniziano con [`PREFISSO`] e li smistano qui;
//! tutto il resto passa com'e' oggi. Un `id` nostro che questo build non
//! conosce si scarta, con una riga di log.
//!
//! [`ID_SCHERMO`]: dal PC al CLI, lo stato dell'input dello schermo
//! dell'agente, `{"v":1,"input":"bloccato"}` o `{"v":1,"input":"libero"}`,
//! solo al cambiamento (src/remotek/schermo.rs).

use hbb_common::{
    bytes::Bytes,
    log,
    message_proto::{Message, Misc, PluginRequest},
};
use serde_json::{json, Value};

/// Gli `id` nostri.
pub const PREFISSO: &str = "remotek.";
/// Lo stato dell'input dello schermo dell'agente.
pub const ID_SCHERMO: &str = "remotek.schermo";

/// L'`id` e' nostro: lo smista questo modulo, non upstream.
pub fn nostra(id: &str) -> bool {
    id.starts_with(PREFISSO)
}

/// Il messaggio con la richiesta `id` e il suo contenuto.
pub fn messaggio(id: &str, contenuto: Vec<u8>) -> Message {
    let mut misc = Misc::new();
    misc.set_plugin_request(PluginRequest {
        id: id.to_owned(),
        content: Bytes::from(contenuto),
        ..Default::default()
    });
    let mut m = Message::new();
    m.set_misc(misc);
    m
}

/// Lo stato dell'input per [`ID_SCHERMO`]: `true` bloccato.
pub fn stato_input(bloccato: bool) -> Message {
    let input = if bloccato { "bloccato" } else { "libero" };
    messaggio(
        ID_SCHERMO,
        json!({"v": 1, "input": input}).to_string().into_bytes(),
    )
}

/// Sul PC, una richiesta nostra dal controllante: l'eventuale risposta da
/// mandargli. Oggi nessuna richiesta del controllante e' attesa: si scarta.
pub fn dal_controllante(id: &str, contenuto: &[u8], controllante: &str) -> Option<Message> {
    log::warn!(
        "richiesta {} dal controllante {} ({} byte): scartata",
        id,
        controllante,
        contenuto.len()
    );
    None
}

/// Nel CLI, una richiesta nostra dal PC.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DalPc {
    /// [`ID_SCHERMO`]: `true` l'input e' bloccato.
    Input(bool),
    /// Un `id` nostro sconosciuto o un contenuto malformato: si scarta.
    Scartata,
}

pub fn dal_pc(id: &str, contenuto: &[u8]) -> DalPc {
    if id != ID_SCHERMO {
        return DalPc::Scartata;
    }
    let Ok(v) = serde_json::from_slice::<Value>(contenuto) else {
        return DalPc::Scartata;
    };
    if v["v"] != 1 {
        return DalPc::Scartata;
    }
    match v["input"].as_str() {
        Some("bloccato") => DalPc::Input(true),
        Some("libero") => DalPc::Input(false),
        _ => DalPc::Scartata,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn richiesta(m: &Message) -> (String, Vec<u8>) {
        let p = m.misc().plugin_request();
        (p.id.clone(), p.content.to_vec())
    }

    #[test]
    fn lo_stato_dell_input_va_e_torna() {
        for bloccato in [true, false] {
            let (id, contenuto) = richiesta(&stato_input(bloccato));
            assert!(nostra(&id));
            assert_eq!(dal_pc(&id, &contenuto), DalPc::Input(bloccato));
        }
        let contenuto: Value = serde_json::from_slice(&richiesta(&stato_input(true)).1).unwrap();
        assert_eq!(contenuto, json!({"v": 1, "input": "bloccato"}));
    }

    #[test]
    fn solo_gli_id_nostri_e_i_contenuti_giusti() {
        assert!(nostra("remotek.schermo") && nostra("remotek.elementi"));
        for altro in ["", "remotek", "plugin.remotek.schermo", "Remotek.schermo"] {
            assert!(!nostra(altro), "{altro}");
        }
        for (id, contenuto) in [
            ("remotek.altro", r#"{"v":1,"input":"bloccato"}"#),
            (ID_SCHERMO, r#"{"v":2,"input":"bloccato"}"#),
            (ID_SCHERMO, r#"{"input":"bloccato"}"#),
            (ID_SCHERMO, r#"{"v":1,"input":"forse"}"#),
            (ID_SCHERMO, r#"{"v":1}"#),
            (ID_SCHERMO, "non json"),
        ] {
            assert_eq!(
                dal_pc(id, contenuto.as_bytes()),
                DalPc::Scartata,
                "{contenuto}"
            );
        }
        assert_eq!(dal_controllante(ID_SCHERMO, b"{}", "1"), None);
    }
}
