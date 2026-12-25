#![allow(clippy::cast_possible_truncation)]

//! Compiles a list of statements into an intermediate form that can be serialized.
//!
//! Since [`Compiled`]'s names and constants lists can be difficult to manage,
//! this module contains structs that allow for the creation of a sort of intermediate form
//! which can generate these lists automatically.
//!
//! The main entrypoint to this is the [`Statements`][crate::Statements] struct, which can be
//! converted to a serializable [`Compiled`] via [`Statements::compile`][crate::Statements].

pub mod coverage;
pub mod optimizer;
pub mod serializer;

use std::{collections::HashMap, ops::Range, sync::Arc};

use hemtt_workspace::{WorkspacePath, reporting::Processed};
use indexmap::IndexSet;
use serializer::CodePointer;

use self::serializer::{Compiled, Constant, Instruction, Instructions, SourceInfo};
use crate::{Error, Expression, Statement, Statements};

impl Statements {
    /// Converts this statements list into a [`Compiled`].
    /// A file name must be provided for debugging purposes.
    ///
    /// # Errors
    /// [`CompileError`] is returned if the statements list contains an invalid name.
    pub fn compile(&self, processed: &Processed) -> CompileResult<Compiled> {
        self.compile_with_debug(processed, None)
    }

    /// Converts this statements list into a [`Compiled`], with an optional debug variant.
    ///
    /// `debug` is the same file preprocessed with `__A3_DEBUG__` defined.
    /// It is stored as a second entry point, which the game uses when started with `-debug`.
    /// Both entry points share the constants, names and file names.
    ///
    /// # Errors
    /// [`CompileError`] is returned if the statements list contains an invalid name,
    /// or exceeds a limit of the SQFC format.
    pub fn compile_with_debug(
        &self,
        processed: &Processed,
        debug: Option<(&Self, &Processed)>,
    ) -> CompileResult<Compiled> {
        let mut ctx = Context {
            constants_cache: IndexSet::new(),
            names_cache: IndexSet::new(),
            // Seeded in source order, so indices match the preprocessed sources
            file_names: processed
                .sources()
                .iter()
                .map(|(s, _)| s.as_virtual_str().into())
                .collect(),
            file_indexes: HashMap::new(),
        };
        let entrypoint_code = self.compile_to_instructions(processed, &mut ctx, true)?;
        let debug_code = debug
            .map(|(statements, processed)| {
                statements.compile_to_instructions(processed, &mut ctx, true)
            })
            .transpose()?;
        // Entry points are always added as new constants, without deduplication
        let mut constants_cache = ctx.constants_cache.into_iter().collect::<Vec<_>>();
        let mut push_entry = |code: Instructions| -> CompileResult<u16> {
            let index = constants_cache
                .len()
                .try_into()
                .map_err(|_| CompileError::TooManyConstants)?;
            constants_cache.push(Constant::Code(code));
            Ok(index)
        };
        let entry_point = push_entry(entrypoint_code)?;
        let debug_entry_point = debug_code.map(&mut push_entry).transpose()?;
        Ok(Compiled {
            entry_point,
            debug_entry_point,
            constants_cache_compression: true,
            constants_cache,
            names_cache: ctx.names_cache.into_iter().collect(),
            file_names: ctx.file_names.into_iter().collect(),
        })
    }

    /// Compiles this statements list to a writer.
    ///
    /// # Errors
    /// [`Error`] is returned if the statements list contains an invalid name.
    pub fn compile_to_writer(
        &self,
        processed: &Processed,
        mut writer: impl std::io::Write,
    ) -> Result<(), Error> {
        Ok(self.compile(processed)?.serialize(&mut writer)?)
    }

    /// Compiles this statements list, with an optional debug variant, to a writer.
    ///
    /// See [`Statements::compile_with_debug`].
    ///
    /// # Errors
    /// [`Error`] is returned if the statements list contains an invalid name.
    pub fn compile_with_debug_to_writer(
        &self,
        processed: &Processed,
        debug: Option<(&Self, &Processed)>,
        mut writer: impl std::io::Write,
    ) -> Result<(), Error> {
        Ok(self
            .compile_with_debug(processed, debug)?
            .serialize(&mut writer)?)
    }

    pub(crate) fn compile_to_instructions(
        &self,
        processed: &Processed,
        ctx: &mut Context,
        is_root: bool,
    ) -> CompileResult<Instructions> {
        let mut instructions = Vec::new();
        for statement in &self.content {
            statement.compile_instructions(&mut instructions, processed, ctx)?;
        }

        let source_pointer = if is_root {
            CodePointer::Constant(u64::from(
                ctx.add_constant(Constant::String(processed.clean_output().into()))?,
            ))
        } else {
            let offset = processed.clean_span(&self.span);
            let length = if self.content.is_empty() {
                0
            } else {
                to_offset(offset.len())?
            };
            CodePointer::Source {
                offset: to_offset(offset.start)?,
                length,
            }
        };
        Ok(Instructions {
            contents: instructions,
            source_pointer,
        })
    }
}

/// Converts a location in the processed file to a [`SourceInfo`].
///
/// # Errors
/// - [`CompileError::TooManyFiles`] if the location is in a file past the 255th source
/// - [`CompileError::LineTooLarge`] if the location is past line 65535 of its file
/// - [`CompileError::OffsetTooLarge`] if the location is past the offset SQFC can store
///
/// # Panics
/// Panics if the location is not mapped.
pub(crate) fn location_to_source(
    processed: &Processed,
    ctx: &mut Context,
    location: &Range<usize>,
) -> CompileResult<SourceInfo> {
    let map = processed.mapping(location.start).expect(
        "location not in mapping, this should not happen as the location is from the processed file",
    ).original();
    let file_index = ctx.file_index(map.path());
    Ok(SourceInfo {
        offset: to_offset(processed.clean_span(location).start)?,
        file_index: file_index
            .try_into()
            .map_err(|_| CompileError::TooManyFiles(ctx.file_names.len()))?,
        file_line: map
            .start()
            .line()
            .try_into()
            .map_err(|_| CompileError::LineTooLarge(map.start().line()))?,
    })
}

/// Convert an offset or length in the processed output to the `u32` SQFC stores
fn to_offset(value: usize) -> CompileResult<u32> {
    value
        .try_into()
        .map_err(|_| CompileError::OffsetTooLarge(value))
}

impl Statement {
    pub(crate) fn compile_instructions(
        &self,
        instructions: &mut Vec<Instruction>,
        processed: &Processed,
        ctx: &mut Context,
    ) -> CompileResult {
        instructions.push(Instruction::EndStatement);
        match *self {
            Self::AssignGlobal(ref name, ref expression, ref location) => {
                expression.compile_instructions(instructions, processed, ctx)?;
                let name_index = ctx.add_name(name)?;
                instructions.push(Instruction::AssignTo(
                    name_index,
                    location_to_source(processed, ctx, location)?,
                ));
            }
            Self::AssignLocal(ref name, ref expression, ref location) => {
                expression.compile_instructions(instructions, processed, ctx)?;
                let name_index = ctx.add_name(name)?;
                instructions.push(Instruction::AssignToLocal(
                    name_index,
                    location_to_source(processed, ctx, location)?,
                ));
            }
            Self::Expression(ref expression, _) => {
                expression.compile_instructions(instructions, processed, ctx)?;
            }
        }

        Ok(())
    }
}

impl Expression {
    pub(crate) fn compile_instructions(
        &self,
        instructions: &mut Vec<Instruction>,
        processed: &Processed,
        ctx: &mut Context,
    ) -> CompileResult {
        match self.compile_constant(processed, ctx)? {
            Some(constant) => {
                fn push_constant(
                    constant: Constant,
                    instructions: &mut Vec<Instruction>,
                    ctx: &mut Context,
                ) -> CompileResult {
                    if let Constant::Array(items) = constant {
                        let len = items.len();
                        for item in items {
                            push_constant(item, instructions, ctx)?;
                        }
                        instructions.push(Instruction::MakeArray(
                            len.try_into().map_err(|_| CompileError::ListTooLong(len))?,
                            SourceInfo {
                                offset: 0,
                                file_index: 0,
                                file_line: 0,
                            },
                        ));
                    } else if let Constant::ConsumableArray(_) = &constant {
                        // Only safe because we know this array will be consumed on use and won't be modifieable
                        instructions.push(Instruction::Push(ctx.add_constant(constant)?));
                    } else {
                        instructions.push(Instruction::Push(ctx.add_constant(constant)?));
                    }
                    Ok(())
                }
                push_constant(constant, instructions, ctx)?;
            }
            None => match *self {
                Self::ConsumableArray(..) => {
                    unreachable!("couldn't make ConsumableArray a const");
                }
                Self::Array(ref array, ref location) => {
                    let array_len = array
                        .len()
                        .try_into()
                        .map_err(|_| CompileError::ListTooLong(array.len()))?;
                    for array_expr in array {
                        array_expr.compile_instructions(instructions, processed, ctx)?;
                    }

                    instructions.push(Instruction::MakeArray(
                        array_len,
                        location_to_source(processed, ctx, location)?,
                    ));
                }
                Self::NularCommand(ref command, ref location) => {
                    let name_index = ctx.add_name(command.as_str())?;
                    instructions.push(Instruction::CallNular(
                        name_index,
                        location_to_source(processed, ctx, location)?,
                    ));
                }
                Self::UnaryCommand(ref command, ref expr, ref location) => {
                    expr.compile_instructions(instructions, processed, ctx)?;
                    let name_index = ctx.add_name(command.as_str())?;
                    instructions.push(Instruction::CallUnary(
                        name_index,
                        location_to_source(processed, ctx, location)?,
                    ));
                }
                Self::BinaryCommand(ref command, ref expr1, ref expr2, ref location) => {
                    expr1.compile_instructions(instructions, processed, ctx)?;
                    expr2.compile_instructions(instructions, processed, ctx)?;
                    let name_index = ctx.add_name(command.as_str())?;
                    instructions.push(Instruction::CallBinary(
                        name_index,
                        location_to_source(processed, ctx, location)?,
                    ));
                }
                Self::Variable(ref name, ref location) => {
                    let name_index = ctx.add_name(name)?;
                    instructions.push(Instruction::GetVariable(
                        name_index,
                        location_to_source(processed, ctx, location)?,
                    ));
                }
                Self::Code(_)
                | Self::String(_, _, _)
                | Self::Number(_, _)
                | Self::Boolean(_, _) => {
                    unreachable!("constant should have been handled")
                }
            },
        }

        Ok(())
    }

    pub(crate) fn compile_constant(
        &self,
        processed: &Processed,
        ctx: &mut Context,
    ) -> CompileResult<Option<Constant>> {
        Ok(match *self {
            Self::Code(ref statements) => Some(Constant::Code(
                statements.compile_to_instructions(processed, ctx, false)?,
            )),
            Self::String(ref string, _, _) => Some(Constant::String(string.clone())),
            Self::Number(crate::Scalar(number), _) => Some(Constant::Scalar(number)),
            Self::Boolean(boolean, _) => Some(Constant::Boolean(boolean)),
            Self::Array(ref array, ..) => array
                .iter()
                .map(|value| value.clone().compile_constant(processed, ctx))
                .collect::<CompileResult<Option<Vec<Constant>>>>()?
                .map(Constant::Array),
            Self::ConsumableArray(ref array, ..) => array
                .iter()
                .map(|value| value.clone().compile_constant(processed, ctx))
                .collect::<CompileResult<Option<Vec<Constant>>>>()?
                .map(Constant::ConsumableArray),
            Self::NularCommand(ref command, ..) if command.is_constant() => {
                let command = try_normalize_name(&command.name)?;
                debug_assert_ne!(
                    &*command, "true",
                    "do not provide `true` as a nular constant command"
                );
                debug_assert_ne!(
                    &*command, "false",
                    "do not provide `false` as a nular constant command"
                );
                Some(Constant::NularCommand(command))
            }
            _ => None,
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CompileError {
    #[error("cannot compile array with {0} elements, the limit is 65535")]
    ListTooLong(usize),
    #[error("too many unique constants, the limit is 65535")]
    TooManyConstants,
    #[error("too many unique command names, the limit is 65535")]
    TooManyNames,
    #[error("code from {0} files, the limit is 255")]
    TooManyFiles(usize),
    #[error("code on line {0}, the limit is 65535")]
    LineTooLarge(usize),
    #[error("code at offset {0}, the limit is 4294967295")]
    OffsetTooLarge(usize),
    #[error("invalid name {0}")]
    InvalidName(String),
}

type CompileResult<T = ()> = Result<T, CompileError>;

#[derive(Debug)]
pub(crate) struct Context {
    constants_cache: IndexSet<Constant>,
    names_cache: IndexSet<Arc<str>>,
    /// Files referenced by [`SourceInfo`], shared by the normal and debug entry points
    file_names: IndexSet<Arc<str>>,
    file_indexes: HashMap<WorkspacePath, usize>,
}

impl Context {
    fn file_index(&mut self, path: &WorkspacePath) -> usize {
        if let Some(index) = self.file_indexes.get(path) {
            return *index;
        }
        let (index, _) = self.file_names.insert_full(path.as_virtual_str().into());
        self.file_indexes.insert(path.clone(), index);
        index
    }

    pub(crate) fn add_constant(&mut self, constant: Constant) -> CompileResult<u16> {
        add_or_get_index(
            &mut self.constants_cache,
            constant,
            CompileError::TooManyConstants,
        )
    }

    pub(crate) fn add_name(&mut self, name: &str) -> CompileResult<u16> {
        add_or_get_index(
            &mut self.names_cache,
            try_normalize_name(name)?,
            CompileError::TooManyNames,
        )
    }
}

fn try_normalize_name(name: &str) -> CompileResult<Arc<str>> {
    let name_lower = name.to_ascii_lowercase();
    if crate::parser::database::is_valid_command(&name_lower) {
        Ok(name_lower.into())
    } else {
        Err(CompileError::InvalidName(name.to_owned()))
    }
}

fn add_or_get_index<T: std::hash::Hash + Eq>(
    collection: &mut IndexSet<T>,
    value: T,
    error: CompileError,
) -> CompileResult<u16> {
    let (index, _) = collection.insert_full(value);
    index.try_into().map_err(|_| error)
}

#[cfg(test)]
mod tests {
    use indexmap::IndexSet;

    use super::{CompileError, Constant, add_or_get_index};

    fn add(set: &mut IndexSet<Constant>, constant: Constant) -> u16 {
        add_or_get_index(set, constant, CompileError::TooManyConstants).expect("index")
    }

    #[test]
    fn constants_are_deduplicated_like_partial_eq() {
        let mut set = IndexSet::new();
        assert_eq!(add(&mut set, Constant::Scalar(1.0)), 0);
        assert_eq!(add(&mut set, Constant::String("a".into())), 1);
        assert_eq!(add(&mut set, Constant::Scalar(1.0)), 0);
        assert_eq!(add(&mut set, Constant::String("a".into())), 1);
        // `total_cmp` treats these as different
        assert_eq!(add(&mut set, Constant::Scalar(-0.0)), 2);
        assert_eq!(add(&mut set, Constant::Scalar(0.0)), 3);
        // nular commands compare case insensitively
        assert_eq!(add(&mut set, Constant::NularCommand("objNull".into())), 4);
        assert_eq!(add(&mut set, Constant::NularCommand("OBJNULL".into())), 4);
        assert_eq!(
            add(
                &mut set,
                Constant::Array(vec![Constant::Boolean(true), Constant::Scalar(2.0)])
            ),
            5
        );
        assert_eq!(
            add(
                &mut set,
                Constant::Array(vec![Constant::Boolean(true), Constant::Scalar(2.0)])
            ),
            5
        );
        // consumable arrays are never equal, so are never shared
        assert_eq!(add(&mut set, Constant::ConsumableArray(vec![])), 6);
        assert_eq!(add(&mut set, Constant::ConsumableArray(vec![])), 7);
    }
}
