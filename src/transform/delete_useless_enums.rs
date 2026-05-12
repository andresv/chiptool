use log::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use super::delete_enums::remove_enum_ids;
use crate::ir::*;

#[derive(Debug, Serialize, Deserialize)]
pub struct DeleteUselessEnums {
    #[serde(default)]
    pub soft: bool,
}

impl DeleteUselessEnums {
    pub fn run(&self, ir: &mut IR) -> anyhow::Result<()> {
        let mut ids: BTreeSet<String> = BTreeSet::new();

        for (id, e) in &ir.enums {
            if is_useless(e) {
                info!("deleting enum {}", id);
                ids.insert(id.clone());
            }
        }

        remove_enum_ids(ir, &ids);

        if !self.soft {
            for id in ids {
                ir.enums.remove(&id);
            }
        }

        Ok(())
    }
}

const USELESS_ZERO_NAMES: &[&str] = &[
    "_0",
    "dis",
    "disable",
    "disabled",
    "off",
    "false",
    "no",
    "busy",
    "pending",
    "discon",
    "disconnect",
    "disconnected",
    "not_detected",
    "invalid",
    "no_effect",
    "passthru",
];
const USELESS_ONE_NAMES: &[&str] = &[
    "_1",
    "en",
    "enable",
    "enabled",
    "on",
    "true",
    "yes",
    "ready",
    "available",
    "connect",
    "connected",
    "detected",
    "valid",
    "set",
    "clr",
];

const NOT_NAMES: &[&str] = &["not", "no", "un", "de", "in"];

fn is_useless(e: &Enum) -> bool {
    match e.bit_size {
        0 => true,
        1 => match e.variants.len() {
            0 => true,
            1 => true,
            2 => {
                let zero = e.variants.iter().find(|v| v.value == 0).unwrap();
                let zero_name = zero.name.to_ascii_lowercase();
                let one = e.variants.iter().find(|v| v.value == 1).unwrap();
                let one_name = one.name.to_ascii_lowercase();

                // Bare "obvious" pair, accepted in either variant ordering:
                // covers both DISABLE=0/ENABLE=1 and the reverse (e.g.
                // EN=0/DIS=1 seen on some Silabs WDOG/TIMER fields).
                let obvious = (USELESS_ZERO_NAMES.iter().any(|s| s == &zero_name)
                    && USELESS_ONE_NAMES.iter().any(|s| s == &one_name))
                    || (USELESS_ZERO_NAMES.iter().any(|s| s == &one_name)
                        && USELESS_ONE_NAMES.iter().any(|s| s == &zero_name));

                // NOT-prefix pair, accepted in either direction:
                // covers NOTVALID/VALID (and the reverse where VALID=0).
                let not = NOT_NAMES.iter().any(|n| {
                    zero_name == format!("{n}{one_name}")
                        || zero_name == format!("{n}_{one_name}")
                        || one_name == format!("{n}{zero_name}")
                        || one_name == format!("{n}_{zero_name}")
                });

                // Shared-prefix on/off pair: variants share a non-empty
                // prefix and end with an "obvious" disable/enable suffix.
                // Covers PRSWUDIS/PRSWUEN, RXEN/RXDIS, TAILGATEOFF/TAILGATEON,
                // etc.
                //
                // Test every (zero_suffix, one_suffix) combination — we can't
                // pick the greedy longest common prefix because that may
                // overshoot the suffix boundary (e.g. TAILGATEOFF / TAILGATEON
                // share "TAILGATEO", leaving "FF"/"N" instead of "OFF"/"ON").
                let shared_prefix_match = |a: &str, b: &str| {
                    USELESS_ZERO_NAMES.iter().any(|z| {
                        USELESS_ONE_NAMES.iter().any(|o| {
                            a.ends_with(z)
                                && b.ends_with(o)
                                && a.len() > z.len()
                                && b.len() > o.len()
                                && &a[..a.len() - z.len()] == &b[..b.len() - o.len()]
                        })
                    })
                };
                let shared_prefix =
                    shared_prefix_match(&zero_name, &one_name)
                        || shared_prefix_match(&one_name, &zero_name);

                obvious || not || shared_prefix
            }
            _ => false, // should never happen, but does happen in practice...
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enum_with(variants: &[(&str, u64)]) -> Enum {
        Enum {
            description: None,
            bit_size: 1,
            variants: variants
                .iter()
                .map(|(n, v)| EnumVariant {
                    description: None,
                    name: (*n).into(),
                    value: *v,
                })
                .collect(),
        }
    }

    #[test]
    fn detects_forward_disable_enable() {
        assert!(is_useless(&enum_with(&[("DISABLE", 0), ("ENABLE", 1)])));
    }

    #[test]
    fn detects_reverse_enable_disable() {
        // EN=0, DIS=1 — Silabs WDOG/TIMER convention.
        assert!(is_useless(&enum_with(&[("EN", 0), ("DIS", 1)])));
    }

    #[test]
    fn detects_reverse_not_prefix() {
        // VALID=0, NOTVALID=1 — Silabs DEVINFO calibration fields.
        assert!(is_useless(&enum_with(&[("VALID", 0), ("NOTVALID", 1)])));
        // REF=0, NOREF=1 — Silabs SYSCFG.
        assert!(is_useless(&enum_with(&[("REF", 0), ("NOREF", 1)])));
    }

    #[test]
    fn detects_shared_prefix_dis_en() {
        // PRSWUDIS/PRSWUEN — Silabs IADC.
        assert!(is_useless(&enum_with(&[("PRSWUDIS", 0), ("PRSWUEN", 1)])));
        assert!(is_useless(&enum_with(&[("PRSWUEN", 0), ("PRSWUDIS", 1)])));
    }

    #[test]
    fn detects_shared_prefix_off_on() {
        // TAILGATEOFF=0, TAILGATEON=1 — Silabs IADC.
        // The longest-common-prefix is "TAILGATEO" (9 chars) which leaves
        // "FF"/"N", neither in the useless list. The detector must try the
        // shorter prefix "TAILGATE" + "OFF"/"ON".
        assert!(is_useless(&enum_with(&[("TAILGATEOFF", 0), ("TAILGATEON", 1)])));
    }

    #[test]
    fn keeps_meaningful_pairs() {
        // Direction, polarity, mode — these carry real semantics.
        assert!(!is_useless(&enum_with(&[("UP", 0), ("DOWN", 1)])));
        assert!(!is_useless(&enum_with(&[("HIGH", 0), ("LOW", 1)])));
        assert!(!is_useless(&enum_with(&[("MASTER", 0), ("SLAVE", 1)])));
        assert!(!is_useless(&enum_with(&[("CONFIG0", 0), ("CONFIG1", 1)])));
    }
}
