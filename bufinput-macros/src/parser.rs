use bufinput_pattern_core::{Quantifier, RuleKind, RuleNode};
use syn::parse::{Parse, ParseStream};
use syn::{Expr, Lit, LitByte, Result, Token, braced, parenthesized, token};

pub(crate) enum Rule {
    Byte(u8),
    Class(Box<Expr>),
    Sequence(Vec<Self>),
    Either(Vec<Self>),
    Repeat(Box<Self>, Quantifier),
}

impl RuleNode for Rule {
    type Predicate = Box<Expr>;

    fn kind(&self) -> RuleKind<'_, Self, Self::Predicate> {
        match self {
            Self::Byte(byte) => RuleKind::Byte(*byte),
            Self::Class(accepts) => RuleKind::Class(accepts),
            Self::Sequence(rules) => RuleKind::Sequence(rules),
            Self::Either(rules) => RuleKind::Either(rules),
            Self::Repeat(rule, quantifier) => RuleKind::Repeat(rule, quantifier),
        }
    }
}

impl Parse for Rule {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let first = parse_sequence(input)?;
        if !input.peek(Token![|]) {
            return Ok(first);
        }

        let mut alternatives = vec![first];
        while input.peek(Token![|]) {
            input.parse::<Token![|]>()?;
            alternatives.push(parse_sequence(input)?);
        }
        Ok(Self::Either(alternatives))
    }
}

fn parse_sequence(input: ParseStream<'_>) -> Result<Rule> {
    let first = parse_repeat(input)?;
    if input.is_empty() || input.peek(Token![|]) {
        return Ok(first);
    }

    let mut rules = vec![first];
    while !input.is_empty() && !input.peek(Token![|]) {
        rules.push(parse_repeat(input)?);
    }
    Ok(Rule::Sequence(rules))
}

fn parse_repeat(input: ParseStream<'_>) -> Result<Rule> {
    let rule = parse_atom(input)?;
    let quantifier = if input.peek(Token![?]) {
        input.parse::<Token![?]>()?;
        Quantifier::Optional
    } else if input.peek(Token![+]) {
        input.parse::<Token![+]>()?;
        Quantifier::OneOrMore
    } else if input.peek(Token![*]) {
        input.parse::<Token![*]>()?;
        Quantifier::ZeroOrMore
    } else {
        return Ok(rule);
    };

    if input.peek(Token![?]) || input.peek(Token![+]) || input.peek(Token![*]) {
        return Err(input.error("only one quantifier is allowed per atom"));
    }
    Ok(Rule::Repeat(Box::new(rule), quantifier))
}

fn parse_atom(input: ParseStream<'_>) -> Result<Rule> {
    if input.peek(LitByte) {
        return Ok(Rule::Byte(input.parse::<LitByte>()?.value()));
    }
    if input.peek(token::Paren) {
        let group;
        parenthesized!(group in input);
        return group.parse::<Rule>();
    }
    if input.peek(token::Brace) {
        let body;
        braced!(body in input);
        let expr: Expr = body.parse()?;
        if !body.is_empty() {
            return Err(body.error("expected a single byte literal or predicate expression"));
        }
        if let Expr::Lit(literal) = &expr
            && let Lit::Byte(byte) = &literal.lit
        {
            return Ok(Rule::Byte(byte.value()));
        }
        return Ok(Rule::Class(Box::new(expr)));
    }
    Err(input.error("expected a byte literal, a predicate in braces, or a parenthesized group"))
}
