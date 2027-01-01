//! Describes the methods of a function block.

use super::super::{AdsMethodParamFlags, AdsTypeSet};
use super::formatter::{already_used, integer_range, invalid};
use super::model::{Attribute, MethodModel, ParamModel, TypeModel};
use super::{AdsType, Result};
use crate::ads::error::AdsDescribeError;

const IN: AdsMethodParamFlags = AdsMethodParamFlags::IN;
const OUT: AdsMethodParamFlags = AdsMethodParamFlags::OUT;
const IN_OUT: AdsMethodParamFlags = IN.union(OUT);

/// The methods of a function block that a client can call (RPC).
///
/// The macro `ads_methods` from [`tcads-derive`](https://docs.rs/tcads-derive) writes this for you, from
/// the functions of an `impl` block. You need it by hand only for methods that you do not have as Rust
/// functions.
///
/// To use it, add `#[ads_type(function_block, methods)]` to the struct, or call
/// [`AdsStructFormatter::methods`](super::AdsStructFormatter::methods).
///
/// This only describes the methods. A server has to answer the calls itself.
///
/// # Example
///
/// ```
/// use tcads_core::{AdsMethods, AdsMethodsFormatter};
///
/// struct Calculator;
///
/// impl AdsMethods for Calculator {
///     fn describe_methods(f: &mut AdsMethodsFormatter<'_>) {
///         f.method("Add").input::<i16>("a").input::<i16>("b").returns::<i32>();
///
///         // A list of any length, like `{attribute 'TcRpcLengthIs' := 'nCount'}`
///         f.method("SumDints")
///             .comment("Adds the numbers of a list")
///             .input::<u32>("nCount")
///             .input_named_with("pData", "POINTER TO DINT", |p| p.length_is("nCount"))
///             .returns::<i32>();
///     }
/// }
/// ```
pub trait AdsMethods {
    /// Describes each method.
    fn describe_methods(f: &mut AdsMethodsFormatter<'_>);
}

/// Describes the methods of a function block. You get one in [`AdsMethods::describe_methods`].
pub struct AdsMethodsFormatter<'a> {
    pub(super) set: &'a mut AdsTypeSet,
    /// The function block, for error messages.
    pub(super) type_name: &'a str,
    pub(super) methods: &'a mut Vec<MethodModel>,
    /// How many of the methods are from the base.
    pub(super) inherited: &'a mut usize,
    pub(super) error: &'a mut Option<AdsDescribeError>,
}

impl AdsMethodsFormatter<'_> {
    /// Adds a method. Describe its parameters in the order of the PLC code.
    ///
    /// If something goes wrong, [`AdsStructFormatter::finish`](super::AdsStructFormatter::finish) returns
    /// the error.
    pub fn method(&mut self, name: &str) -> AdsMethodFormatter<'_> {
        let mut others = self.methods.iter();
        if let Some(at) = others.position(|other| other.name.eq_ignore_ascii_case(name)) {
            // A method replaces the one of the base
            if at < *self.inherited {
                self.methods.remove(at);
                *self.inherited -= 1;
            } else {
                self.error.get_or_insert(already_used(name));
            }
        }
        self.methods.push(MethodModel {
            name: name.into(),
            number: None,
            comment: String::new(),
            attributes: Vec::new(),
            return_type: None,
            params: Vec::new(),
        });
        let last = self.methods.len() - 1;
        AdsMethodFormatter {
            set: self.set,
            type_name: self.type_name,
            method: &mut self.methods[last],
            error: self.error,
        }
    }
}

/// Describes one method.
///
/// Each kind of parameter has four functions. `input` takes the type from Rust, and `input_named` takes
/// its PLC name, such as `WORD`. With `_with`, you can add options, such as a comment.
pub struct AdsMethodFormatter<'a> {
    set: &'a mut AdsTypeSet,
    type_name: &'a str,
    method: &'a mut MethodModel,
    error: &'a mut Option<AdsDescribeError>,
}

impl AdsMethodFormatter<'_> {
    /// Sets the comment of the method.
    pub fn comment(self, comment: &str) -> Self {
        self.method.comment = comment.into();
        self
    }

    /// Sets the place in the table of methods, which TwinCAT decides.
    #[cfg(feature = "tmc")]
    pub(crate) fn number(self, number: Option<u32>) -> Self {
        self.method.number = number;
        self
    }

    /// Adds an attribute to the method. A PLC with TwinCAT 3.1.4024 does not send it.
    pub fn attribute(self, name: &str, value: &str) -> Self {
        self.method.attributes.push((name.into(), value.into()));
        self
    }

    /// Adds an input, like `VAR_INPUT`.
    pub fn input<T: AdsType>(self, name: &str) -> Self {
        self.input_with::<T>(name, |options| options)
    }

    /// Adds an input with options.
    pub fn input_with<T: AdsType>(
        self,
        name: &str,
        options: impl FnOnce(AdsParamOptions) -> AdsParamOptions,
    ) -> Self {
        let param = self.set.need::<T>();
        self.param(name, param, IN, options)
    }

    /// Adds an input whose type you know by its PLC name.
    pub fn input_named(self, name: &str, type_name: &str) -> Self {
        self.input_named_with(name, type_name, |options| options)
    }

    /// Adds an input by the PLC name of its type, with options.
    pub fn input_named_with(
        self,
        name: &str,
        type_name: &str,
        options: impl FnOnce(AdsParamOptions) -> AdsParamOptions,
    ) -> Self {
        let param = self.set.named(type_name);
        self.param(name, param, IN, options)
    }

    /// Adds an output, like `VAR_OUTPUT`.
    pub fn output<T: AdsType>(self, name: &str) -> Self {
        self.output_with::<T>(name, |options| options)
    }

    /// Adds an output with options.
    pub fn output_with<T: AdsType>(
        self,
        name: &str,
        options: impl FnOnce(AdsParamOptions) -> AdsParamOptions,
    ) -> Self {
        let param = self.set.need::<T>();
        self.param(name, param, OUT, options)
    }

    /// Adds an output whose type you know by its PLC name.
    pub fn output_named(self, name: &str, type_name: &str) -> Self {
        self.output_named_with(name, type_name, |options| options)
    }

    /// Adds an output by the PLC name of its type, with options.
    pub fn output_named_with(
        self,
        name: &str,
        type_name: &str,
        options: impl FnOnce(AdsParamOptions) -> AdsParamOptions,
    ) -> Self {
        let param = self.set.named(type_name);
        self.param(name, param, OUT, options)
    }

    /// Adds a parameter that the method can change, like `VAR_IN_OUT`. A client sends the value and gets
    /// the new one back. The PLC describes its type as `REFERENCE TO T`.
    ///
    /// For an `ARRAY` without a name of its own, a PLC wants an address instead, and so does this description.
    /// Give the array a name, such as `T_Row`, if clients should call the method.
    pub fn in_out<T: AdsType>(self, name: &str) -> Self {
        self.in_out_with::<T>(name, |options| options)
    }

    /// Adds a parameter that the method can change, with options.
    pub fn in_out_with<T: AdsType>(
        self,
        name: &str,
        options: impl FnOnce(AdsParamOptions) -> AdsParamOptions,
    ) -> Self {
        let param = self.set.need::<T>();
        self.param(name, param, IN_OUT, options)
    }

    /// Adds a parameter that the method can change, whose type you know by its PLC name.
    pub fn in_out_named(self, name: &str, type_name: &str) -> Self {
        self.in_out_named_with(name, type_name, |options| options)
    }

    /// Adds a parameter that the method can change by the PLC name of its type, with options.
    pub fn in_out_named_with(
        self,
        name: &str,
        type_name: &str,
        options: impl FnOnce(AdsParamOptions) -> AdsParamOptions,
    ) -> Self {
        let param = self.set.named(type_name);
        self.param(name, param, IN_OUT, options)
    }

    /// Sets the type of the return value. Without this, the method returns nothing.
    pub fn returns<T: AdsType>(self) -> Self {
        let value = self.set.need::<T>();
        self.return_type(value)
    }

    /// Sets the type of the return value by its PLC name, such as `HRESULT`.
    pub fn returns_named(self, type_name: &str) -> Self {
        let value = self.set.named(type_name);
        self.return_type(value)
    }

    fn return_type(self, value: Result<TypeModel>) -> Self {
        match value {
            Ok(value) => self.method.return_type = Some(value.name),
            Err(error) => {
                self.error.get_or_insert(error);
            }
        }
        self
    }

    fn param(
        mut self,
        name: &str,
        param: Result<TypeModel>,
        direction: AdsMethodParamFlags,
        options: impl FnOnce(AdsParamOptions) -> AdsParamOptions,
    ) -> Self {
        let options = options(AdsParamOptions::default());
        if let Err(error) = self.try_param(name, param, direction, options) {
            self.error.get_or_insert(error);
        }
        self
    }

    fn try_param(
        &mut self,
        name: &str,
        param: Result<TypeModel>,
        mut direction: AdsMethodParamFlags,
        options: AdsParamOptions,
    ) -> Result {
        let mut param = param?;
        if name.is_empty() {
            return Err(self.invalid("a parameter has no name"));
        }
        if self.find(name).is_some() {
            return Err(already_used(name));
        }

        let is_pointer = param.name.starts_with("POINTER TO ") || param.name == "PVOID";
        if let Some(rpc_direction) = options.rpc_direction {
            if direction != IN || !is_pointer {
                let reason =
                    format!("only an input that is a pointer can be returned, not `{name}`");
                return Err(self.invalid(&reason));
            }
            direction = rpc_direction;
        } else if direction == OUT && param.name.starts_with("POINTER TO ") {
            direction |= AdsMethodParamFlags::RPC_OUT_PTR;
        }
        let length_is = match &options.length {
            Some(length) if is_pointer => self.length_is(name, length)?,
            Some(_) => {
                let reason = format!("only a pointer can have a length, not `{name}`");
                return Err(self.invalid(&reason));
            }
            None => 0,
        };
        if direction == IN_OUT && options.rpc_direction.is_none() && !options.is_reference {
            param = self.set.named(&format!("REFERENCE TO {}", param.name))?;
        }

        if options.has_no_direction {
            direction = AdsMethodParamFlags::empty();
        }
        self.method.params.push(ParamModel {
            name: name.into(),
            type_name: param.name,
            comment: options.comment,
            attributes: options.attributes,
            direction,
            length_is,
        });
        Ok(())
    }

    fn find(&self, name: &str) -> Option<usize> {
        let mut params = self.method.params.iter();
        params.position(|param| param.name.eq_ignore_ascii_case(name))
    }

    /// The number of the parameter with the length. TwinCAT ignores the attribute if something is wrong
    /// with it, and then the method takes one value. Here, that is an error.
    fn length_is(&self, list: &str, length: &str) -> Result<u16> {
        let Some(index) = self.find(length) else {
            let reason = format!("there is no parameter `{length}` before the list `{list}`");
            return Err(self.invalid(&reason));
        };
        let param = &self.method.params[index];
        let mut number = self.set.model(&param.type_name)?;
        if number.is_indirect {
            number = self.set.model(&number.type_name)?;
        }
        if !param.direction.is_input() || integer_range(number).is_none() {
            let reason = format!("the length `{length}` is not an input with an integer type");
            return Err(self.invalid(&reason));
        }
        u16::try_from(index + 1).map_err(|_| self.invalid("it has too many parameters"))
    }

    fn invalid(&self, reason: &str) -> AdsDescribeError {
        invalid(
            self.type_name,
            &format!("method `{}`: {reason}", self.method.name),
        )
    }
}

/// What you can say about a parameter of a method.
#[derive(Debug, Default)]
pub struct AdsParamOptions {
    comment: String,
    attributes: Vec<Attribute>,
    length: Option<String>,
    rpc_direction: Option<AdsMethodParamFlags>,
    /// The type of a `VAR_IN_OUT` is already given as `REFERENCE TO T`.
    is_reference: bool,
    /// TwinCAT does not say whether it is an input.
    has_no_direction: bool,
}

impl AdsParamOptions {
    #[cfg(feature = "tmc")]
    pub(crate) fn has_no_direction(mut self) -> Self {
        self.has_no_direction = true;
        self
    }

    #[cfg(feature = "tmc")]
    pub(crate) fn already_reference(mut self) -> Self {
        self.is_reference = true;
        self
    }

    /// Sets the comment.
    pub fn comment(mut self, comment: &str) -> Self {
        self.comment = comment.into();
        self
    }

    /// Adds an attribute. A PLC with TwinCAT 3.1.4024 does not send it.
    ///
    /// Attributes that start with `TcRpc` are not for this. TwinCAT does not send them, because they have
    /// their own place in the description. Use [`length_is`](Self::length_is),
    /// [`rpc_out`](Self::rpc_out) and [`rpc_in_out`](Self::rpc_in_out) for them.
    pub fn attribute(mut self, name: &str, value: &str) -> Self {
        self.attributes.push((name.into(), value.into()));
        self
    }

    /// The pointer is a list, and another parameter says how many values it has, like
    /// `{attribute 'TcRpcLengthIs' := 'nCount'}`. For a `PVOID`, a value is one byte.
    ///
    /// The other parameter has to come first, and it has to be an input with an integer type. TwinCAT
    /// ignores the attribute otherwise. Here, you get an error.
    ///
    /// A `POINTER TO ARRAY` stays an address, so a client cannot send a list for it. Give the array a name
    /// of its own, such as `T_Row`, and use `POINTER TO T_Row`.
    pub fn length_is(mut self, parameter: &str) -> Self {
        self.length = Some(parameter.into());
        self
    }

    /// The method writes to the values behind a pointer input, and the client gets them, like
    /// `{attribute 'TcRpcDirection' := 'out'}`.
    pub fn rpc_out(mut self) -> Self {
        self.rpc_direction = Some(OUT);
        self
    }

    /// The method reads and writes the values behind a pointer input, like
    /// `{attribute 'TcRpcDirection' := 'inout'}`.
    pub fn rpc_in_out(mut self) -> Self {
        self.rpc_direction = Some(IN_OUT);
        self
    }
}
