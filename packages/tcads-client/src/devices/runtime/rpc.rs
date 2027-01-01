use super::symbol_cache::SymbolCache;
use crate::devices::ads_device::check_data_len;
use indexmap::IndexSet;
use tcads_core::{
    AdsArrayInfo, AdsMethodInfo, AdsMethodParamInfo, AdsStringEncoding, AdsTypeCategory,
    AdsTypeInfo,
};
use tcads_serde::TypeProvider;
use tcads_serde::resolvers::{ResolvedField, marked_encoding, resolve_alias};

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

/// The type a pointer points to. A `PVOID` and a `PCCH` point to bytes.
fn pointer_target(type_name: &str) -> Option<&str> {
    match type_name {
        "PVOID" | "PCCH" => Some("BYTE"),
        _ => type_name.strip_prefix("POINTER TO "),
    }
}

/// The types that pointer parameters point to, if they are not cached yet.
///
/// The PLC does not take an address for a pointer parameter, but the values it points to.
pub fn missing_pointer_targets(
    cache: &SymbolCache,
    method: &AdsMethodInfo,
) -> crate::Result<IndexSet<String>> {
    let types = cache.types()?;
    let ptr_size = types.get_platform_ptr_size();
    let mut missing = IndexSet::new();

    for parameter in method
        .parameters()
        .iter()
        .filter(|p| p.flags().is_reference())
    {
        let Some(info) = types.get_type_info(parameter.type_name()) else {
            continue;
        };
        // An alias can stand for a pointer. If a part of the chain is missing, it is fetched first.
        if let Ok(info) = resolve_alias(info, &*types, ptr_size)
            && let Some(target) = pointer_target(info.name())
            && types.get_type_info(target).is_none()
        {
            missing.insert(target.to_string());
        }
    }

    Ok(missing)
}

/// Returns `true` if the PLC wants an address for a reference to an array.
///
/// It does this for an array type without a name, also in a `VAR_IN_OUT`, and does not set `BY_REF` then.
/// The size does not always tell: an `ARRAY[0..3] OF INT` is as large as an address.
fn is_array_address(
    parameter: &AdsMethodParamInfo,
    provider: &impl TypeProvider,
) -> crate::Result<bool> {
    if parameter.flags().is_reference() {
        return Ok(false);
    }
    let raw = provider
        .get_type_info(parameter.type_name())
        .ok_or_else(|| tcads_serde::Error::TypeNotFound(parameter.type_name().to_string()))?;
    let ptr_size = provider.get_platform_ptr_size();
    let info = resolve_alias(raw, provider, ptr_size)?;
    if AdsTypeCategory::determine(info, ptr_size) != AdsTypeCategory::Reference {
        return Ok(false);
    }
    let target = resolve_rpc_parameter_type(info.name(), provider)?;
    Ok(!target.array_infos().is_empty())
}

/// Resolves what the PLC takes or returns for a parameter: its type, or for a pointer the type it
/// points to.
fn parameter_type<'p>(
    parameter: &AdsMethodParamInfo,
    provider: &'p impl TypeProvider,
) -> crate::Result<&'p AdsTypeInfo> {
    if is_array_address(parameter, provider)? {
        return Err(crate::Error::AddressExpected {
            parameter: parameter.name().into(),
            type_name: parameter.type_name().into(),
        });
    }
    let info = resolve_rpc_parameter_type(parameter.type_name(), provider)?;
    match pointer_target(info.name()) {
        Some(target) if parameter.flags().is_reference() => {
            resolve_rpc_parameter_type(target, provider)
        }
        _ => Ok(info),
    }
}

/// How many elements each parameter of a method has, for the ones that are a list. A list is a pointer
/// with the attribute `TcRpcLengthIs`.
pub type ListLengths = Vec<Option<[AdsArrayInfo; 1]>>;

/// Finds out how long the lists of a method call are, from the values of their length parameters.
pub fn list_lengths(
    method: &AdsMethodInfo,
    inputs: impl serde::Serialize,
    provider: &impl TypeProvider,
) -> crate::Result<ListLengths> {
    let parameters = method.parameters();
    let mut lengths = vec![None; parameters.len()];

    // The index of each list, and of the parameter with its length.
    let lists: Vec<(usize, usize)> = parameters
        .iter()
        .enumerate()
        .filter_map(|(i, parameter)| Some((i, parameter.dynamic_length_param_index()?)))
        .collect();
    if lists.is_empty() {
        return Ok(lengths);
    }

    let is_input = |index: &usize| parameters.get(*index).is_some_and(|p| p.flags().is_input());
    if let Some((list, _)) = lists.iter().find(|(_, length)| !is_input(length)) {
        return Err(tcads_serde::Error::Custom(format!(
            "the length of '{}' is not an input of the method",
            parameters[*list].name()
        ))
        .into());
    }

    for &(list, _) in &lists {
        let parameter = &parameters[list];
        let info = resolve_rpc_parameter_type(parameter.type_name(), provider)?;
        if !parameter.flags().is_reference() && pointer_target(info.name()).is_some() {
            return Err(crate::Error::AddressExpected {
                parameter: parameter.name().into(),
                type_name: parameter.type_name().into(),
            });
        }
    }

    // The positions among the inputs only.
    let indices: Vec<usize> = lists
        .iter()
        .map(|&(_, length)| (0..length).filter(is_input).count())
        .collect();
    let fields = input_fields(method, provider, AdsStringEncoding::default(), &lengths)?;
    let numbers = tcads_serde::rpc_numbers(inputs, &fields, &indices, provider)?;

    for ((list, _), count) in lists.into_iter().zip(numbers) {
        lengths[list] = Some([AdsArrayInfo::new(0, count)]);
    }
    Ok(lengths)
}

/// Puts the fields of a method call one after another.
struct Layout<'p, P: TypeProvider> {
    provider: &'p P,
    /// The encoding of every `STRING` without a mark.
    project: AdsStringEncoding,
    size: u32,
    fields: Vec<ResolvedField<'p>>,
}

impl<'p, P: TypeProvider> Layout<'p, P> {
    fn new(provider: &'p P, project: AdsStringEncoding) -> Self {
        Self {
            provider,
            project,
            size: 0,
            fields: Vec::new(),
        }
    }

    fn push(
        &mut self,
        name: &'p str,
        type_info: &'p AdsTypeInfo,
        mark: Option<AdsStringEncoding>,
        length: Option<&'p [AdsArrayInfo; 1]>,
    ) -> crate::Result<()> {
        let count = length.map_or(1, |[dimension]| dimension.element_count());
        let size = u64::from(type_info.size()) * u64::from(count);
        let end = u64::from(self.size) + size;
        check_data_len(usize::try_from(end).unwrap_or(usize::MAX))?;
        let end = end as u32; // Fits, because it is not larger than a message.

        let encoding = marked_encoding(mark, type_info, self.provider).or(Some(self.project));
        let field = ResolvedField::new(self.size, end - self.size, type_info)
            .with_name(name)
            .with_encoding(encoding);
        self.fields.push(match length {
            Some(dimensions) => field.with_dimensions(dimensions),
            None => field,
        });
        self.size = end;
        Ok(())
    }
}

/// Resolved input fields: one per `VAR_INPUT` or `VAR_IN_OUT` parameter, in declared
/// order, tightly packed.
///
/// Every parameter's type must already be resolved in `provider`
/// (see [`missing_method_types`]/[`missing_nested_types`]/[`missing_pointer_targets`]).
pub fn input_fields<'p>(
    method: &'p AdsMethodInfo,
    provider: &'p impl TypeProvider,
    project: AdsStringEncoding,
    lengths: &'p ListLengths,
) -> crate::Result<Vec<ResolvedField<'p>>> {
    let mut layout = Layout::new(provider, project);
    for (p, length) in method.parameters().iter().zip(lengths) {
        if p.flags().is_input() {
            let type_info = parameter_type(p, provider)?;
            layout.push(p.name(), type_info, p.string_encoding(), length.as_ref())?;
        }
    }
    Ok(layout.fields)
}

/// Resolved output fields: the return value first (if the method has one),
/// then one per `VAR_OUTPUT` or `VAR_IN_OUT` parameter, in declared order, tightly
/// packed.
///
/// Every parameter's type must already be resolved in `provider`
/// (see [`missing_method_types`]/[`missing_nested_types`]/[`missing_pointer_targets`]).
pub fn output_fields<'p>(
    method: &'p AdsMethodInfo,
    provider: &'p impl TypeProvider,
    project: AdsStringEncoding,
    lengths: &'p ListLengths,
) -> crate::Result<Vec<ResolvedField<'p>>> {
    let mut layout = Layout::new(provider, project);
    if let Some(ret) = method.return_type() {
        let type_info = resolve_rpc_parameter_type(ret.name(), provider)?;
        layout.push("<return>", type_info, method.string_encoding(), None)?;
    }
    for (p, length) in method.parameters().iter().zip(lengths) {
        if p.flags().is_output() {
            let type_info = parameter_type(p, provider)?;
            layout.push(p.name(), type_info, p.string_encoding(), length.as_ref())?;
        }
    }
    Ok(layout.fields)
}

#[cfg(test)]
mod tests {
    use super::super::test_types::{alias, dint, method, number, structure, with_methods};
    use super::*;
    use crate::Error;
    use tcads_core::{
        AdsMethodFlags, AdsMethodParamFlags, AdsTypeId, AdsTypeSet, AdsTypeTarget, Guid,
    };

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
        let lengths = vec![None; 3];
        let fields = input_fields(
            find_method(&block, "Run").unwrap(),
            &*types,
            AdsStringEncoding::default(),
            &lengths,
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
        let lengths = vec![None; 3];
        let fields = output_fields(
            find_method(&block, "Run").unwrap(),
            &*types,
            AdsStringEncoding::default(),
            &lengths,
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
            input_fields(reset, &*types, AdsStringEncoding::default(), &vec![])
                .unwrap()
                .is_empty()
        );
        assert!(
            output_fields(reset, &*types, AdsStringEncoding::default(), &vec![])
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn an_unknown_parameter_type_is_an_error() {
        let (block, cache) = (block(), SymbolCache::new(8));
        let types = cache.types().unwrap();
        assert!(matches!(
            input_fields(find_method(&block, "Run").unwrap(), &*types, AdsStringEncoding::default(), &vec![None; 3]),
            Err(Error::Serde(tcads_serde::Error::TypeNotFound(name))) if name == "DINT"
        ));
    }

    /// A parameter of type `UDINT`, or a pointer to `DINT` with its length in the parameter before.
    fn parameter(name: &str, type_name: &str, flags: AdsMethodParamFlags) -> AdsMethodParamInfo {
        let length = if name == "pList" { 1 } else { 0 };
        let (id, guid) = (AdsTypeId::UInt32, Guid::default());
        AdsMethodParamInfo::new(4, 4, id, flags, guid, length, name, type_name)
    }

    fn list_method(pointer: AdsMethodParamFlags) -> AdsMethodInfo {
        AdsMethodInfo::new(0, NONE, "List").with_parameters([
            parameter("nCount", "UDINT", IN),
            parameter(
                "pList",
                "POINTER TO DINT",
                pointer | AdsMethodParamFlags::BY_REF,
            ),
            parameter("nLast", "UDINT", IN),
        ])
    }

    fn list_types() -> SymbolCache {
        let cache = SymbolCache::new(8);
        let udint = number("UDINT", AdsTypeId::UInt32, 4);
        let pointer = number("POINTER TO DINT", AdsTypeId::BigType, 8);
        cache.insert_types([udint, pointer]).unwrap();
        cache
    }

    /// The bytes of a call, or the error, as the runtime does it.
    fn call(method: &AdsMethodInfo, inputs: impl serde::Serialize) -> crate::Result<Vec<u8>> {
        let cache = list_types();
        cache.insert_types([dint()]).unwrap();
        let types = cache.types().unwrap();
        let lengths = list_lengths(method, &inputs, &*types)?;
        let fields = input_fields(method, &*types, AdsStringEncoding::default(), &lengths)?;
        let mut bytes = vec![0; fields.iter().map(|f| f.size() as usize).sum()];
        tcads_serde::to_rpc_fields(inputs, &mut bytes, fields.into(), &*types)?;
        Ok(bytes)
    }

    #[test]
    fn a_pointer_needs_the_type_it_points_to() {
        let (cache, method) = (list_types(), list_method(IN));
        let missing = missing_pointer_targets(&cache, &method).unwrap();
        assert_eq!(missing.iter().collect::<Vec<_>>(), ["DINT"]);

        cache.insert_types([dint()]).unwrap();
        assert!(missing_pointer_targets(&cache, &method).unwrap().is_empty());
    }

    #[test]
    fn a_list_is_sent_after_its_length() {
        let bytes = call(&list_method(IN), (2u32, vec![5, 7], 9u32)).unwrap();
        assert_eq!(bytes, [2, 0, 0, 0, 5, 0, 0, 0, 7, 0, 0, 0, 9, 0, 0, 0]);

        let bytes = call(&list_method(IN), (0u8, Vec::<i32>::new(), 9u32)).unwrap();
        assert_eq!(bytes, [0, 0, 0, 0, 9, 0, 0, 0]);
    }

    #[test]
    fn a_list_must_have_the_length_it_says() {
        use tcads_serde::Error::{LossyConversion, ShapeMismatch};
        let method = list_method(IN);
        for list in [vec![], vec![1], vec![1, 2, 3]] {
            assert!(matches!(
                call(&method, (2u32, list, 9u32)),
                Err(Error::Serde(ShapeMismatch { .. }))
            ));
        }
        assert!(matches!(
            call(&method, (-1, vec![1], 9u32)),
            Err(Error::Serde(LossyConversion { .. }))
        ));
        // Nothing is allocated for it.
        assert!(matches!(
            call(&method, (u32::MAX, vec![1], 9u32)),
            Err(Error::TooLarge { .. })
        ));
    }

    #[test]
    fn a_list_can_be_an_output() {
        let cache = list_types();
        cache.insert_types([dint()]).unwrap();
        let types = cache.types().unwrap();
        let method = list_method(OUT);
        let lengths = list_lengths(&method, (3u32, 9u32), &*types).unwrap();
        let encoding = AdsStringEncoding::default();
        let inputs = input_fields(&method, &*types, encoding, &lengths).unwrap();
        assert_eq!(
            layout(&inputs),
            [("nCount", 0, 4, "UDINT"), ("nLast", 4, 4, "UDINT")]
        );

        let outputs = output_fields(&method, &*types, encoding, &lengths).unwrap();
        assert_eq!(layout(&outputs), [("pList", 0, 12, "DINT")]);
        let bytes = [1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0];
        let list: Vec<i32> = tcads_serde::from_rpc_field(&bytes, &outputs[0], &*types).unwrap();
        assert_eq!(list, [1, 2, 3]);
    }

    /// The PLC does not set the flag for a pointer to an array, and wants an address.
    #[test]
    fn a_list_is_never_sent_as_an_address() {
        let method = AdsMethodInfo::new(0, NONE, "Rows").with_parameters([
            parameter("nCount", "UDINT", IN),
            parameter("pList", "POINTER TO DINT", IN),
        ]);
        assert!(matches!(
            call(&method, (1u32, vec![5])),
            Err(Error::AddressExpected { parameter, .. }) if &*parameter == "pList"
        ));
    }

    /// The PLC does not set the flag for a reference to an array without a name, and wants an address.
    #[test]
    fn an_array_is_never_sent_as_an_address() {
        const REF: AdsMethodParamFlags = AdsMethodParamFlags::BY_REF;
        let (plain, named) = ("REFERENCE TO ARRAY [0..3] OF INT", "REFERENCE TO T_Row");
        let mut plc = AdsTypeSet::new(AdsTypeTarget::X64_4026);
        plc.add_with("T_Row", |f| f.array::<i16>(&[(0, 4)]))
            .unwrap();
        plc.add_named(plain).unwrap();
        plc.add_named(named).unwrap();
        let cache = SymbolCache::new(8);
        cache.insert_types(plc).unwrap();
        let types = cache.types().unwrap();
        let fields = |type_name: &str, flags| -> crate::Result<(u32, u32)> {
            let method = AdsMethodInfo::new(0, NONE, "Row")
                .with_parameters([parameter("aRow", type_name, flags)]);
            let (encoding, lengths) = (AdsStringEncoding::default(), vec![None]);
            let inputs = input_fields(&method, &*types, encoding, &lengths)?;
            let inputs = inputs.iter().map(ResolvedField::size).sum::<u32>();
            let outputs = output_fields(&method, &*types, encoding, &lengths)?;
            Ok((inputs, outputs.iter().map(ResolvedField::size).sum::<u32>()))
        };
        for flags in [IN, OUT, IN | OUT] {
            assert!(matches!(
                fields(plain, flags),
                Err(Error::AddressExpected { parameter, type_name })
                    if &*parameter == "aRow" && &*type_name == plain
            ));
        }
        // These are values
        assert_eq!(fields(named, IN | OUT | REF).unwrap(), (8, 8));
        assert_eq!(fields("ARRAY [0..3] OF INT", IN).unwrap(), (8, 0));
    }

    /// The PLC then takes one value.
    #[test]
    fn a_pointer_without_a_length_is_one_value() {
        let method = AdsMethodInfo::new(0, NONE, "One").with_parameters([
            parameter("pOne", "POINTER TO DINT", IN | AdsMethodParamFlags::BY_REF),
            parameter("nLast", "UDINT", IN),
        ]);
        let bytes = call(&method, (5, 9u32)).unwrap();
        assert_eq!(bytes, [5, 0, 0, 0, 9, 0, 0, 0]);
    }

    #[test]
    fn untyped_pointers_point_to_bytes() {
        assert_eq!(pointer_target("PVOID"), Some("BYTE"));
        assert_eq!(pointer_target("POINTER TO ST_Pair"), Some("ST_Pair"));
        assert_eq!(pointer_target("DINT"), None);
    }
}
