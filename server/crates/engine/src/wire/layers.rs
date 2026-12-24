//! Simulcast layers on the wire.

use allez_domain as dom;
use allez_protocol as wire;
use serde_json::Value;

use super::{frame, json, ms};

/// Wire layer id for a layer index (`r0`..`r2`).
pub fn layer_id(index: u8) -> Option<wire::LayerId> {
    match index {
        0 => Some(wire::LayerId::R0),
        1 => Some(wire::LayerId::R1),
        2 => Some(wire::LayerId::R2),
        _ => None,
    }
}

/// Layer index for a wire layer id.
pub fn layer_index(id: wire::LayerId) -> u8 {
    match id {
        wire::LayerId::R0 => 0,
        wire::LayerId::R1 => 1,
        wire::LayerId::R2 => 2,
    }
}

/// Domain layer -> wire layer.
pub fn layer(l: &dom::Layer) -> Option<wire::Layer> {
    Some(wire::Layer { id: layer_id(l.index)?, width: l.width.map(i64::from), height: l.height.map(i64::from), max_bitrate_bps: l.max_bitrate_bps.map(ms), max_fps: None })
}

/// Simulcast layers offered in a produce's `rtp_parameters.encodings`,
/// with the sizes the publisher states in `sizes` (optional). One encoding
/// (or none) is a single stream: no layers. Several must carry rids `r0`,
/// `r1`, … in order; the domain checks the rest.
pub fn layers_of(rtp_parameters: &serde_json::Map<String, Value>, sizes: Option<&[wire::Layer]>) -> Result<Vec<dom::Layer>, String> {
    let encodings = rtp_parameters.get("encodings").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    if encodings.len() <= 1 {
        return Ok(vec![]);
    }
    encodings
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let index = u8::try_from(i).map_err(|_| "too many encodings".to_owned())?;
            if e.get("rid").and_then(Value::as_str) != Some(format!("r{i}").as_str()) {
                return Err("simulcast encodings must have rids r0, r1, r2 in order".to_owned());
            }
            Ok(dom::Layer { index, max_bitrate_bps: e.get("maxBitrate").and_then(Value::as_u64), width: None, height: None })
        })
        .collect::<Result<Vec<_>, String>>()
        .and_then(|layers| with_sizes(layers, sizes))
}

/// Attach stated sizes: one per layer, ids in order, positive, and not
/// shrinking from one layer to the next (they are client-supplied).
fn with_sizes(mut layers: Vec<dom::Layer>, sizes: Option<&[wire::Layer]>) -> Result<Vec<dom::Layer>, String> {
    let Some(sizes) = sizes.filter(|s| !s.is_empty()) else { return Ok(layers) };
    let bad = || "layers must give a positive, non-shrinking size per encoding, ids in order".to_owned();
    if sizes.len() != layers.len() {
        return Err(bad());
    }
    let mut last = (0, 0);
    for (layer, size) in layers.iter_mut().zip(sizes) {
        let w = size.width.and_then(|v| u32::try_from(v).ok()).ok_or_else(bad)?;
        let h = size.height.and_then(|v| u32::try_from(v).ok()).ok_or_else(bad)?;
        if layer_index(size.id) != layer.index || w == 0 || h == 0 || w < last.0 || h < last.1 {
            return Err(bad());
        }
        last = (w, h);
        (layer.width, layer.height) = (Some(w), Some(h));
    }
    Ok(layers)
}

/// `subscription.layer` for one consumer.
pub fn subscription_layer_frame(consumer_id: &str, layer: Option<u8>, reason: wire::SubscriptionLayerEventReason) -> String {
    frame("subscription.layer", None, None, json(&wire::SubscriptionLayerEvent { consumer_id: consumer_id.to_owned(), layer: layer.and_then(layer_id), reason }))
}

/// `media.send_layers` for a publisher.
pub fn send_layers_frame(track_id: &str, max_layer: u8) -> Option<String> {
    Some(frame("media.send_layers", None, None, json(&wire::MediaSendLayersEvent { track_id: track_id.to_owned(), max_layer: layer_id(max_layer)? })))
}

/// `subscription.level` for a viewer.
pub fn subscription_level_frame(level: u8) -> String {
    frame("subscription.level", None, None, json(&wire::SubscriptionLevelEvent { level: i64::from(level) }))
}
