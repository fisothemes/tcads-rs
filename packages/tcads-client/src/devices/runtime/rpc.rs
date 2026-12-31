use super::symbol_cache::SymbolCache;
use indexmap::IndexSet;
use tcads_core::{AdsMethodInfo, AdsStringEncoding, AdsTypeCategory, AdsTypeInfo};
use tcads_serde::TypeProvider;
use tcads_serde::resolvers::{ResolvedField, marked_encoding};

/// Finds a method by name on an already-resolved type.
pub fn find_method<'m>(
    type_info: &'m AdsTypeInfo,
    method_name: &str,
) -> crate::Result<&'m AdsMethodInfo> {
    let method = type_info
        .method_infos()
        .iter()
        .find(|m| m.name().eq_ignore_ascii_case(method_name))
        .ok_or_else(|| crate::Error::MethodNotFound {
            type_name: type_info.name().into(),
            method_name: method_name.into(),
        })?;

    if method.flags().is_not_callable() {
        return Err(crate::Error::MethodNotCallable {
            method_name: method.name().into(),
        });
    }

    Ok(method)
}

/// Every type name a method's parameters (return value, `VAR_INPUT`,
/// `VAR_OUTPUT`, `VAR_IN_OUT`) reference that isn't already cached.
pub fn missing_method_types(
    cache: &SymbolCache,
    method: &AdsMethodInfo,
) -> crate::Result<IndexSet<String>> {
    let mut missing = IndexSet::new();

    if let Some(ret) = method.return_type()
        && !cache.contains_type(ret.name())?
    {
        missing.insert(ret.name().to_string());
    }

    for p in method.parameters() {
        if !cache.contains_type(p.type_name())? {
            missing.insert(p.type_name().to_string());
        }
    }

    Ok(missing)
}

/// Type names reachable from `type_names`' own nested fields that the cache
/// doesn't have yet, for the next round of batched fetching: the same
/// level-by-level pattern `resolve_multi_symbols` already uses, just seeded
/// from a method's parameter type names instead of a symbol's own type name.
pub fn missing_nested_types<'a>(
    cache: &SymbolCache,
    type_names: impl IntoIterator<Item = &'a str>,
) -> crate::Result<IndexSet<String>> {
    let mut missing = IndexSet::new();
    for name in type_names {
        for t in cache.missing_types(name)? {
            missing.insert(t);
        }
    }
    Ok(missing)
}

/// The RPC-specific half of pre-fetching: for each of `type_names` that's
/// already cached and turns out to be a `Reference` or `Alias`, returns the
/// real underlying type name it points to, if that isn't cached yet either.
pub fn missing_rpc_indirections<'a>(
    cache: &SymbolCache,
    type_names: impl IntoIterator<Item = &'a str>,
) -> crate::Result<IndexSet<String>> {
    let types = cache.types()?;
    let ptr_size = types.get_platform_ptr_size();
    let mut missing = IndexSet::new();

    for name in type_names {
        let Some(info) = types.get_type_info(name) else {
            continue;
        };
        if matches!(
            AdsTypeCategory::determine(info, ptr_size),
            AdsTypeCategory::Reference | AdsTypeCategory::Alias
        ) {
            let target = info.type_name();
            if types.get_type_info(target).is_none() {
                missing.insert(target.to_string());
            }
        }
    }

    Ok(missing)
}

/// Peels through `Reference`/`Alias` wrapping to the real underlying type,
/// for a single RPC parameter's type name.
pub fn resolve_rpc_parameter_type<'p>(
    type_name: &str,
    provider: &'p impl TypeProvider,
) -> crate::Result<&'p AdsTypeInfo> {
    let raw = provider
        .get_type_info(type_name)
        .ok_or_else(|| tcads_serde::Error::TypeNotFound(type_name.to_string()))?;
    let ptr_size = provider.get_platform_ptr_size();
    Ok(tcads_serde::resolvers::resolve_indirection(
        raw, provider, ptr_size,
    )?)
}

/// Resolved input fields: one per `VAR_INPUT` or `VAR_IN_OUT` parameter, in declared
/// order, tightly packed.
///
/// Every parameter's type must already be resolved in `provider`
/// (see [`missing_method_types`]/[`missing_nested_types`]).
pub fn input_fields<'p>(
    method: &'p AdsMethodInfo,
    provider: &'p impl TypeProvider,
    project: AdsStringEncoding,
) -> crate::Result<Vec<ResolvedField<'p>>> {
    let encoding = |mark, type_info: &AdsTypeInfo| {
        marked_encoding(mark, type_info, provider).or(Some(project))
    };
    let mut offset = 0u32;
    method
        .parameters()
        .iter()
        .filter(|p| p.flags().is_input())
        .map(|p| {
            let type_info = resolve_rpc_parameter_type(p.type_name(), provider)?;
            let size = type_info.size();
            let field = ResolvedField::new(offset, size, type_info)
                .with_name(p.name())
                .with_encoding(encoding(p.string_encoding(), type_info));
            offset += size;
            Ok(field)
        })
        .collect()
}

/// Resolved output fields: the return value first (if the method has one),
/// then one per `VAR_OUTPUT` or `VAR_IN_OUT` parameter, in declared order, tightly
/// packed.
///
/// Every parameter's type must already be resolved in `provider`
/// (see [`missing_method_types`]/[`missing_nested_types`]).
pub fn output_fields<'p>(
    method: &'p AdsMethodInfo,
    provider: &'p impl TypeProvider,
    project: AdsStringEncoding,
) -> crate::Result<Vec<ResolvedField<'p>>> {
    let encoding = |mark, type_info: &AdsTypeInfo| {
        marked_encoding(mark, type_info, provider).or(Some(project))
    };
    let mut offset = 0u32;
    let mut fields = Vec::new();

    if let Some(ret) = method.return_type() {
        let type_info = resolve_rpc_parameter_type(ret.name(), provider)?;
        let size = type_info.size();
        fields.push(
            ResolvedField::new(offset, size, type_info)
                .with_name("<return>")
                .with_encoding(encoding(method.string_encoding(), type_info)),
        );
        offset += size;
    }

    for p in method.parameters().iter().filter(|p| p.flags().is_output()) {
        let type_info = resolve_rpc_parameter_type(p.type_name(), provider)?;
        let size = type_info.size();
        fields.push(
            ResolvedField::new(offset, size, type_info)
                .with_name(p.name())
                .with_encoding(encoding(p.string_encoding(), type_info)),
        );
        offset += size;
    }

    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::super::test_types::{alias, dint, method, structure, with_methods};
    use super::*;
    use crate::Error;
    use tcads_core::{AdsMethodFlags, AdsMethodParamFlags};

    const NONE: AdsMethodFlags = AdsMethodFlags::empty();
    const IN: AdsMethodParamFlags = AdsMethodParamFlags::IN;
    const OUT: AdsMethodParamFlags = AdsMethodParamFlags::OUT;

    /// A function block with one method: it returns a `DINT`, and has an input, an output and a
    /// `VAR_IN_OUT`.
    fn block() -> AdsTypeInfo {
        let parameters = [
            ("nIn", "DINT", IN),
            ("stOut", "ST_Pair", OUT),
            ("nBoth", "REFERENCE TO DINT", IN | OUT),
        ];
        let methods = [
            method("Run", "DINT", NONE, &parameters),
            method("Reset", "", NONE, &[]),
            method("Hidden", "", AdsMethodFlags::NOT_CALLABLE, &[]),
        ];
        with_methods("FB_Test", 16, &[("value", "DINT", 8)], &methods)
    }

    fn all_types() -> SymbolCache {
        let cache = SymbolCache::new(8);
        let pair = structure("ST_Pair", 8, &[("a", "DINT", 0), ("b", "DINT", 4)]);
        let reference = alias("REFERENCE TO DINT", "DINT", 8);
        cache.insert_types([dint(), pair, reference]).unwrap();
        cache
    }

    #[test]
    fn find_method_ignores_case() {
        let block = block();
        assert_eq!(find_method(&block, "RESET").unwrap().name(), "Reset");
    }

    #[test]
    fn find_method_says_why_a_method_cannot_be_called() {
        let block = block();
        assert!(matches!(
            find_method(&block, "Stop"),
            Err(Error::MethodNotFound { type_name, method_name })
                if &*type_name == "FB_Test" && &*method_name == "Stop"
        ));
        assert!(matches!(
            find_method(&block, "hidden"),
            Err(Error::MethodNotCallable { method_name }) if &*method_name == "Hidden"
        ));
    }

    #[test]
    fn missing_method_types_lists_each_type_once() {
        let block = block();
        let run = find_method(&block, "Run").unwrap();

        let missing = missing_method_types(&SymbolCache::new(8), run).unwrap();
        let expected = ["DINT", "ST_Pair", "REFERENCE TO DINT"];
        assert_eq!(missing.iter().collect::<Vec<_>>(), expected);

        assert!(missing_method_types(&all_types(), run).unwrap().is_empty());
    }

    #[test]
    fn missing_nested_types_looks_into_structs() {
        let cache = SymbolCache::new(8);
        let pair = structure("ST_Pair", 8, &[("a", "DINT", 0), ("b", "DINT", 4)]);
        cache.insert_types([pair]).unwrap();

        let missing = missing_nested_types(&cache, ["ST_Pair", "ST_Other"]).unwrap();
        assert_eq!(missing.iter().collect::<Vec<_>>(), ["DINT", "ST_Other"]);
    }

    #[test]
    fn missing_rpc_indirections_looks_behind_references_and_aliases() {
        let cache = SymbolCache::new(8);
        let reference = alias("REFERENCE TO DINT", "DINT", 8);
        cache
            .insert_types([reference, alias("T_Id", "UDINT", 4)])
            .unwrap();
        let names = ["REFERENCE TO DINT", "T_Id", "ST_Unknown"];

        let missing = missing_rpc_indirections(&cache, names).unwrap();
        assert_eq!(missing.iter().collect::<Vec<_>>(), ["DINT", "UDINT"]);

        cache.insert_types([dint()]).unwrap();
        let missing = missing_rpc_indirections(&cache, names).unwrap();
        assert_eq!(missing.iter().collect::<Vec<_>>(), ["UDINT"]);
    }

    /// The name, offset, size and real type of each field.
    fn layout<'a>(fields: &[ResolvedField<'a>]) -> Vec<(&'a str, u32, u32, &'a str)> {
        fields
            .iter()
            .map(|f| (f.name(), f.offset(), f.size(), f.type_info().name()))
            .collect()
    }

    #[test]
    fn inputs_are_packed_in_order() {
        let (block, cache) = (block(), all_types());
        let types = cache.types().unwrap();
        let fields = input_fields(
            find_method(&block, "Run").unwrap(),
            &*types,
            AdsStringEncoding::default(),
        )
        .unwrap();
        assert_eq!(
            layout(&fields),
            [("nIn", 0, 4, "DINT"), ("nBoth", 4, 4, "DINT")]
        );
    }

    #[test]
    fn outputs_start_with_the_return_value() {
        let (block, cache) = (block(), all_types());
        let types = cache.types().unwrap();
        let fields = output_fields(
            find_method(&block, "Run").unwrap(),
            &*types,
            AdsStringEncoding::default(),
        )
        .unwrap();
        assert_eq!(
            layout(&fields),
            [
                ("<return>", 0, 4, "DINT"),
                ("stOut", 4, 8, "ST_Pair"),
                ("nBoth", 12, 4, "DINT")
            ]
        );
    }

    #[test]
    fn a_method_can_have_no_inputs_and_outputs() {
        let (block, cache) = (block(), SymbolCache::new(8));
        let types = cache.types().unwrap();
        let reset = find_method(&block, "Reset").unwrap();
        assert!(
            input_fields(reset, &*types, AdsStringEncoding::default())
                .unwrap()
                .is_empty()
        );
        assert!(
            output_fields(reset, &*types, AdsStringEncoding::default())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn an_unknown_parameter_type_is_an_error() {
        let (block, cache) = (block(), SymbolCache::new(8));
        let types = cache.types().unwrap();
        assert!(matches!(
            input_fields(find_method(&block, "Run").unwrap(), &*types, AdsStringEncoding::default()),
            Err(Error::Serde(tcads_serde::Error::TypeNotFound(name))) if name == "DINT"
        ));
    }
}
