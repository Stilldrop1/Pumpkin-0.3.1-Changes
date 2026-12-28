//! How messages name a dimension.
use super::World;
use pumpkin_util::text::TextComponent;

impl World {
    /// The name for messages. Those of vanilla are shown by their id, as in vanilla. The others can
    /// be translated as `dimension.<namespace>.<path>`.
    #[must_use]
    pub fn display_name(&self) -> TextComponent {
        name_of(self.dimension.minecraft_name)
    }
}

#[expect(deprecated, reason = "the key is only known when the server runs")]
fn name_of(id: &'static str) -> TextComponent {
    match id.split_once(':') {
        Some((namespace, path)) if namespace != "minecraft" => {
            let path = path.replace('/', ".");
            let key = format!("dimension.{namespace}.{path}");
            TextComponent::translate(key, []).with_fallback(id)
        }
        _ => TextComponent::text(id),
    }
}

#[cfg(test)]
mod tests {
    use super::name_of;

    #[test]
    fn only_own_dimensions_have_names_to_translate() {
        let sent = |id| serde_json::to_value(name_of(id)).unwrap();
        let own = sent("kit:deep/mine");
        assert_eq!(own["translate"], "dimension.kit.deep.mine");
        assert_eq!(own["fallback"], "kit:deep/mine");
        assert_eq!(name_of("kit:deep/mine").get_text(), "kit:deep/mine");
        let vanilla = sent("minecraft:the_end");
        assert!(vanilla.get("translate").is_none());
        assert_eq!(name_of("minecraft:the_end").get_text(), "minecraft:the_end");
    }
}
