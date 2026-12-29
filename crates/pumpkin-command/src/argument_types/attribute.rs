use crate::{
    argument_types::FromStringReader,
    argument_types::argument_type::{ArgumentType, JavaClientArgumentType},
    context::command_context::CommandContext,
    errors::command_syntax_error::CommandSyntaxError,
    errors::error_types::CommandErrorType,
    string_reader::StringReader,
    suggestion::suggestions::{Suggestions, SuggestionsBuilder},
};
use pumpkin_data::attributes::Attributes;
use pumpkin_data::mod_attributes;
use pumpkin_data::translation;
use pumpkin_protocol::java::client::play::SuggestionProviders;
use pumpkin_util::identifier::Identifier;
use pumpkin_util::text::TextComponent;

pub const INVALID_ATTRIBUTE_ERROR_TYPE: CommandErrorType<1> = CommandErrorType::new(
    translation::java::ARGUMENT_ID_INVALID,
    translation::java::ARGUMENT_ID_INVALID,
);

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct AttributeArgumentType;

impl<S: crate::source::CommandSource> ArgumentType<S> for AttributeArgumentType {
    type Item = Attributes;

    fn parse(&self, reader: &mut StringReader) -> Result<Self::Item, CommandSyntaxError> {
        let identifier = Identifier::from_reader(reader)?;
        let ident_str = identifier.to_string();

        let attr = mod_attributes::by_name(&ident_str)
            .cloned()
            .ok_or_else(|| {
                INVALID_ATTRIBUTE_ERROR_TYPE.create(reader, TextComponent::text(ident_str))
            })?;

        Ok(attr)
    }

    fn client_side_parser(&'_ self) -> JavaClientArgumentType {
        JavaClientArgumentType::Resource {
            identifier: Identifier::vanilla_static("attribute"),
        }
    }

    fn override_suggestion_providers(&self) -> Option<SuggestionProviders> {
        // Clients only know the attributes of vanilla.
        (!mod_attributes::declared().is_empty()).then_some(SuggestionProviders::AskServer)
    }

    fn list_suggestions(
        &self,
        _context: &CommandContext<S>,
        builder: SuggestionsBuilder,
    ) -> Suggestions {
        builder
            .filter_and_suggest_iter(
                Attributes::ALL
                    .iter()
                    .chain(mod_attributes::declared().iter().copied())
                    .map(|a| a.name),
            )
            .build()
    }
}

impl AttributeArgumentType {
    pub fn get<S: crate::source::CommandSource>(
        context: &CommandContext<S>,
        name: &str,
    ) -> Result<Attributes, CommandSyntaxError> {
        context.get_argument::<Attributes>(name).cloned()
    }
}
