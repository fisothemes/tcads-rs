//! Loads the types and variables of a PLC project from its `.tmc` file.

mod file;
mod loader;

use super::{AdsSymbolSet, AdsTypeSet, AdsTypeTarget};
use crate::ads::error::AdsTmcError;
use file::{File, Module};
use loader::Loader;

/// The `.tmc` file of a PLC project.
///
/// TwinCAT writes it into the folder of the PLC project each time you build. It has the types, the methods that
/// a client can call, and the variables with their addresses. A server can use it to act as that PLC.
///
/// This needs the feature `tmc`.
///
/// <div class="warning">
///
/// The addresses are those of the last build. A client should ask the PLC instead, because a program that was
/// built before or after can have its variables in other places.
///
/// </div>
///
/// # Example
///
/// ```
/// use tcads_core::{AdsSymbolSet, AdsTmcFile, AdsTypeSet, AdsTypeTarget};
///
/// fn main() -> Result<(), Box<dyn std::error::Error>> {
///     // Usually from `std::fs::read_to_string("TestPlc.tmc")`
///     let text = r#"<?xml version="1.0"?>
///         <TcModuleClass>
///             <Modules>
///                 <Module TcSmClass="TComPlcObjDef" TargetPlatform="TwinCAT RT (x64)">
///                     <DataAreas>
///                         <DataArea>
///                             <AreaNo AreaType="Internal">3</AreaNo>
///                             <Symbol>
///                                 <Name>MAIN.nCount</Name>
///                                 <BitSize>16</BitSize>
///                                 <BaseType>INT</BaseType>
///                                 <BitOffs>3072000</BitOffs>
///                             </Symbol>
///                         </DataArea>
///                     </DataAreas>
///                 </Module>
///             </Modules>
///         </TcModuleClass>"#;
///     let file = AdsTmcFile::parse(text)?;
///
///     let mut types = AdsTypeSet::new(AdsTypeTarget::X64_4026);
///     let mut symbols = AdsSymbolSet::new();
///     file.add_symbols(&mut types, &mut symbols)?;
///
///     let count = symbols.get("MAIN.nCount").unwrap();
///     assert_eq!(count.type_name(), "INT");
///     assert_eq!(count.index_offset().as_u32(), 384000);
///     Ok(())
/// }
/// ```
///
/// # Limits
///
/// - The file does not say which version of TwinCAT it is for. You choose it with the [`AdsTypeTarget`].
/// - Start values are not loaded.
/// - Most of your own types have no GUID in the file. They get one that is made from their content, and it is
///   not the one of the PLC.
#[derive(Debug, Clone)]
pub struct AdsTmcFile {
    file: File,
    shared: Option<File>,
}

impl AdsTmcFile {
    /// Reads the text of a file.
    pub fn parse(text: &str) -> Result<Self, AdsTmcError> {
        Ok(Self {
            file: File::parse(text)?,
            shared: None,
        })
    }

    /// Looks up types in a second file, if they are missing in this one.
    ///
    /// The file of a project does not describe some types of TwinCAT itself, such as `OTCID` and `ITcUnknown`.
    /// They are in `TcBaseTypes.tmc`, which is part of the TwinCAT installation. With TwinCAT 3.1.4026, for
    /// example, it is in
    /// `C:\Program Files (x86)\Beckhoff\TwinCAT\3.1\Components\Base\Build_4026.x\Config\Io`.
    ///
    /// Only the types that the project uses are added to the sets. Without this file, a missing type is another
    /// name for its bytes, such as `DWORD` for 4 bytes. [`unknown_types`](Self::unknown_types) lists them.
    pub fn with_shared_types(mut self, file: AdsTmcFile) -> Self {
        self.shared = Some(file.file);
        self
    }

    /// The names of the types that are used but not described.
    pub fn unknown_types(&self) -> Vec<&str> {
        // The size of a pointer makes no difference for the names
        let loader = self.loader(AdsTypeTarget::X64_4026);
        loader.unknown(&self.file).into_iter().collect()
    }

    /// Adds all types of the file, also those that no variable uses. Types that are already there stay as they
    /// are.
    ///
    /// Returns how many types were added. If this fails, `types` does not change.
    pub fn add_types(&self, types: &mut AdsTypeSet) -> Result<usize, AdsTmcError> {
        for module in &self.file.modules {
            check_platform(module, types.target())?;
        }
        let mut new = types.clone();
        let mut loader = self.loader(types.target());
        for ty in &self.file.types {
            loader.add_type(&mut new, ty)?;
        }
        new.write_new()?;
        let count = new.len() - types.len();
        *types = new;
        Ok(count)
    }

    /// Adds all variables at the addresses of the file, and the types that they need.
    ///
    /// `symbols` has to be empty, because the addresses are fixed. You can add your own variables afterwards.
    /// The variables can be in several memory areas, see [`AdsSymbolSet::memory_size_of`].
    ///
    /// Returns how many variables were added. If this fails, both sets do not change.
    pub fn add_symbols(
        &self,
        types: &mut AdsTypeSet,
        symbols: &mut AdsSymbolSet,
    ) -> Result<usize, AdsTmcError> {
        if !symbols.is_empty() {
            return Err(AdsTmcError::NotEmpty);
        }
        let not_one_plc = |reason: &str| AdsTmcError::NotOnePlc {
            reason: reason.into(),
        };
        let module = match self.file.modules.as_slice() {
            [] => return Err(not_one_plc("it has no module")),
            [module] if module.is_plc => module,
            [_] => return Err(not_one_plc("its module is not a PLC program")),
            _ => return Err(not_one_plc("it has several modules")),
        };
        check_platform(module, types.target())?;

        let mut new = types.clone();
        let mut loader = self.loader(types.target());
        let mut infos = Vec::new();
        for area in &module.areas {
            let Some(group) = area.group else {
                let reason = format!("the memory area `{}` is not known", area.kind);
                return Err(not_one_plc(&reason));
            };
            for variable in &area.variables {
                infos.extend(loader.variable(&mut new, group, variable)?);
            }
        }
        new.write_new()?;
        let count = infos.len();
        let mut filled = AdsSymbolSet::new();
        filled.fill(infos)?;
        *symbols = filled;
        *types = new;
        Ok(count)
    }

    fn loader(&self, target: AdsTypeTarget) -> Loader<'_> {
        let files: Vec<_> = [&self.file].into_iter().chain(&self.shared).collect();
        Loader::new(&files, target)
    }
}

/// A platform that is not known, such as a new one, is not checked.
fn check_platform(module: &Module, target: AdsTypeTarget) -> Result<(), AdsTmcError> {
    let pointer_size = if module.platform.contains("(x86") {
        4
    } else if module.platform.contains("(x64") {
        8
    } else {
        return Ok(());
    };
    if pointer_size == target.pointer_size() {
        return Ok(());
    }
    Err(AdsTmcError::WrongPlatform {
        platform: module.platform.clone(),
        pointer_size: target.pointer_size(),
    })
}
