//! Game Values and mapping them from commands

use std::ops::Range;

use arma3_wiki::model::{Arg, Call, Param, Value};
use indexmap::IndexSet;
#[allow(unused_imports)]
use tracing::{trace, warn};

use crate::{Expression, parser::database::Database};

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub enum GameValue {
    Anything,
    /// as in z = call {x=1}
    Assignment,
    #[allow(clippy::type_complexity)]
    Array(Option<Vec<Vec<(Self, Range<usize>)>>>, Option<ArrayType>),
    Boolean(Option<Expression>),
    Code(Option<Expression>),
    Config,
    Control,
    DiaryRecord,
    Display,
    ForType(Option<Vec<Expression>>),
    Group,
    HashMap,
    IfType,
    Location,
    Namespace,
    Number(Option<Expression>),
    Nothing(NilSource),
    Object,
    ScriptHandle,
    Side,
    String(Option<Expression>),
    StructuredText,
    SwitchType,
    Task,
    TeamMember,
    WhileType,
    WithType,
    Flag(FlagType),
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub enum ArrayType {
    Color,
    // Pos2d,
    PosAGL,
    // PosAGLS,
    PosASL,
    PosASLW,
    PosATL,
    /// from object's center `getPosWorld`
    PosWorld,
    PosRelative,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub enum NilSource {
    Generic,
    ExplicitNil,
    CommandReturn,  // poison
    FunctionReturn, // poison
    PrivateArray,
    EmptyStack,    // poison
    IfWithoutElse, // poison
    SwitchWithoutDefault,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub enum FlagType {
    FromUinamespace(Expression, String),
    FromProfilenamespace(Expression, String),
    MismatchedTypes,
}

impl GameValue {
    #[must_use]
    /// Gets cmd return types based on input types
    ///
    /// The return is (return type, expected lhs, expected rhs)
    pub fn from_cmd(
        expression: &Expression,
        lhs_set: Option<&IndexSet<Self>>,
        rhs_set: Option<&IndexSet<Self>>,
        database: &Database,
    ) -> (IndexSet<Self>, IndexSet<Self>, IndexSet<Self>) {
        let mut return_types = IndexSet::new();
        let cmd_name = expression.command_name().expect("has a name");
        let Some(command) = database.wiki().commands().get(cmd_name) else {
            println!("cmd {cmd_name} not in db?");
            return (
                IndexSet::from([Self::Anything]),
                IndexSet::new(),
                IndexSet::new(),
            );
        };

        let mut expected_lhs = IndexSet::new();
        let mut expected_rhs = IndexSet::new();
        let mut lhs_matched_all = true;
        let mut rhs_matched_all = true;

        for syntax in command.syntax() {
            // println!("syntax {:?}", syntax.call());
            match syntax.call() {
                Call::Nular => {
                    if !matches!(expression, Expression::NularCommand(..)) {
                        continue;
                    }
                }
                Call::Unary(rhs_arg) => {
                    if !matches!(expression, Expression::UnaryCommand(..))
                        || !{
                            let (is_match, expected) = Self::match_set_to_arg(
                                cmd_name,
                                rhs_set.expect("unary rhs"),
                                rhs_arg,
                                syntax.params(),
                            );
                            rhs_matched_all = rhs_matched_all && is_match;
                            expected_rhs.extend(expected);
                            is_match
                        }
                    {
                        continue;
                    }
                }
                Call::Binary(lhs_arg, rhs_arg) => {
                    let is_binary_commend = matches!(expression, Expression::BinaryCommand(..));
                    if !is_binary_commend {
                        continue;
                    }
                    let left_is_match = {
                        let (is_match, expected) = Self::match_set_to_arg(
                            cmd_name,
                            lhs_set.expect("binary lhs"),
                            lhs_arg,
                            syntax.params(),
                        );
                        lhs_matched_all = lhs_matched_all && is_match;
                        expected_lhs.extend(expected);
                        is_match
                    };
                    let right_is_match = {
                        let (is_match, expected) = Self::match_set_to_arg(
                            cmd_name,
                            rhs_set.expect("binary rhs"),
                            rhs_arg,
                            syntax.params(),
                        );
                        rhs_matched_all = rhs_matched_all && is_match;
                        expected_rhs.extend(expected);
                        is_match
                    };
                    if !left_is_match || !right_is_match {
                        continue;
                    }
                }
            }
            let value = &syntax.ret().0;
            let game_value = Self::from_wiki_value(value, NilSource::CommandReturn);
            // println!("match syntax {syntax:?}");
            return_types.extend(game_value);
        }
        if rhs_matched_all {
            expected_rhs.clear();
        }
        if lhs_matched_all {
            expected_lhs.clear();
        }
        // println!("lhs_set {lhs_set:?}");
        // println!("rhs_set {rhs_set:?}");
        // println!(
        //     "cmd [{}] = {}:{:?}",
        //     cmd_name,
        //     return_types.len(),
        //     return_types
        // );
        (return_types, expected_lhs, expected_rhs)
    }

    #[must_use]
    pub fn match_set_to_arg(
        cmd_name: &str,
        set: &IndexSet<Self>,
        arg: &Arg,
        params: &[Param],
    ) -> (bool, IndexSet<Self>) {
        match arg {
            Arg::Item(name) => {
                let Some(param) = params.iter().find(|p| p.name() == name) else {
                    if !WIKI_CMDS_IGNORE_MISSING_PARAM.contains(&cmd_name) {
                        // warn!("cmd {cmd_name} - param {name} not found");
                    }
                    return (true, IndexSet::new());
                };
                let (is_match, expected_gvs) =
                    Self::match_set_to_value(set, param.typ(), param.optional());
                let mut expected = IndexSet::new();
                expected.extend(expected_gvs);
                (is_match, expected)
            }
            Arg::Array(arg_array) => {
                let mut expected = IndexSet::new();
                let is_match = set.iter().any(|s| {
                    match s {
                        Self::Anything | Self::Array(None, _) => true,
                        Self::Array(Some(gv_array), _) => {
                            let mut expected_array_args = Vec::new();
                            // println!("{cmd_name}: array (gv: {}) expected (arg: {})", gv_array.len(), arg_array.len());
                            // note: some syntaxes take more than others
                            for (index, arg) in arg_array.iter().enumerate() {
                                let possible = if index < gv_array.len() {
                                    gv_array[index].iter().map(|(gv, _)| gv.clone()).collect()
                                } else {
                                    IndexSet::new()
                                };
                                let (is_match, expected_gv) =
                                    Self::match_set_to_arg(cmd_name, &possible, arg, params);
                                // Convert IndexSet<GameValue> to Vec<(GameValue, Range<usize>)> with dummy ranges.
                                expected_array_args
                                    .push(expected_gv.into_iter().map(|gv| (gv, 0..0)).collect());
                                if !is_match {
                                    if let Arg::Array(args) = arg {
                                        // handle edge case on varidic cmds that take arrays (e.g. `createHashMapFromArray`)
                                        if args.iter().any(|a| match a {
                                            Arg::Array(_) => false,
                                            Arg::Item(name) => {
                                                !params.iter().any(|p| p.name() == name) // test if has missing args inside the array
                                            }
                                        }) {
                                            // println!("using special exception for varidic array from {cmd_name}"); // only ~4 cmds need this
                                            continue;
                                        }
                                    }
                                    // println!("array arg {index} no match {arg:?} in {s:?}");
                                    expected.insert(Self::Array(Some(expected_array_args), None));
                                    return false;
                                }
                            }
                            true
                        }
                        _ => {
                            expected.insert(Self::Array(None, None));
                            false
                        }
                    }
                });
                (is_match, expected)
            }
        }
    }

    #[must_use]
    /// checks if a set of `GameValues` matches a wiki Value (with optional flag)
    /// returns the expected `GameValue` types
    pub fn match_set_to_value(
        set: &IndexSet<Self>,
        right_wiki: &Value,
        optional: bool,
    ) -> (bool, IndexSet<Self>) {
        // println!("Checking {set:?} against {right_wiki:?} [O:{optional}]");
        let right = Self::from_wiki_value(right_wiki, NilSource::CommandReturn);
        if optional && (set.is_empty() || set.iter().any(|gv| matches!(gv, Self::Nothing(_)))) {
            return (true, right);
        }
        (
            set.iter()
                .any(|gv| right.iter().any(|r| Self::match_values(gv, r))),
            right,
        )
    }

    #[must_use]
    /// matches values are compatible (Anything will always match)
    pub fn match_values(left: &Self, right: &Self) -> bool {
        if matches!(left, Self::Anything) || matches!(right, Self::Anything) {
            return true;
        }
        if let (Self::Array(_, Some(lpos)), Self::Array(_, Some(rpos))) = (left, right)
            && lpos != rpos
        {
            // ToDo: Handle matching array types better eg: AGLS vs AGL
            // false-positive:
            /*
               private _dropPos = _target modelToWorld [0.4, 0.75, 0]; //offset someone unconscious isn't lying over it
               _dropPos set [2, ((getPosASL _target) select 2)];
               _holder setPosASL _dropPos;
            */
            // println!("array mismatch {lpos:?}!={rpos:?}");
            // return false;
        }
        std::mem::discriminant(left) == std::mem::discriminant(right)
    }
    #[must_use]
    /// Maps from `Wiki:Value` to Set of `GameValues`
    pub fn from_wiki_value(value: &Value, nil_type: NilSource) -> IndexSet<Self> {
        match value {
            Value::Anything | Value::EdenEntity => IndexSet::from([Self::Anything]),
            Value::ArrayColor
            | Value::ArrayColorRgb
            | Value::ArrayColorRgba
            | Value::ArrayDate
            | Value::ArraySized { .. }
            | Value::ArrayUnknown
            | Value::ArrayUnsized { .. }
            | Value::Vector3d
            | Value::Position // position is often too generic to match?
            | Value::Waypoint => IndexSet::from([Self::Array(None, None)]),
            // Value::Position3dAGLS => Self::Array(None, Some(ArrayType::PosAGLS)),
            Value::Position3dAGLS | Value::Position3dAGL => IndexSet::from([Self::Array(None, Some(ArrayType::PosAGL))]), // merge
            Value::Position3dASL => IndexSet::from([Self::Array(None, Some(ArrayType::PosASL))]),
            Value::Position3DASLW => IndexSet::from([Self::Array(None, Some(ArrayType::PosASLW))]),
            Value::Position3dATL => IndexSet::from([Self::Array(None, Some(ArrayType::PosATL))]),
            Value::Boolean => IndexSet::from([Self::Boolean(None)]),
            Value::Code => IndexSet::from([Self::Code(None)]),
            Value::Config => IndexSet::from([Self::Config]),
            Value::Control => IndexSet::from([Self::Control]),
            Value::DiaryRecord => IndexSet::from([Self::DiaryRecord]),
            Value::Display => IndexSet::from([Self::Display]),
            Value::ForType => IndexSet::from([Self::ForType(None)]),
            Value::Group => IndexSet::from([Self::Group]),
            Value::HashMapUnknown => IndexSet::from([Self::HashMap]),
            Value::IfType => IndexSet::from([Self::IfType]),
            Value::Location => IndexSet::from([Self::Location]),
            Value::Namespace => IndexSet::from([Self::Namespace]),
            Value::Nothing => IndexSet::from([Self::Nothing(nil_type)]),
            Value::Number => IndexSet::from([Self::Number(None)]),
            Value::Object => IndexSet::from([Self::Object]),
            Value::ScriptHandle => IndexSet::from([Self::ScriptHandle]),
            Value::Side => IndexSet::from([Self::Side]),
            Value::String => IndexSet::from([Self::String(None)]),
            Value::SwitchType => IndexSet::from([Self::SwitchType]),
            Value::StructuredText => IndexSet::from([Self::StructuredText]),
            Value::Task => IndexSet::from([Self::Task]),
            Value::TeamMember => IndexSet::from([Self::TeamMember]),
            Value::WhileType => IndexSet::from([Self::WhileType]),
            Value::WithType => IndexSet::from([Self::WithType]),
            Value::OneOf(vec) => {
                let mut set = IndexSet::new();
                for (v, _) in vec {
                    set.extend(Self::from_wiki_value(v, nil_type.clone()));
                }
                set
            }
            Value::Unknown => {
                #[cfg(debug_assertions)]
                trace!("wiki has syntax with [unknown] type");
                IndexSet::from([Self::Anything])
            }
            _ => {
                #[cfg(debug_assertions)]
                warn!("wiki type [{value:?}] not matched");
                IndexSet::from([Self::Anything])
            }
        }
    }
    #[must_use]
    /// Gets a generic version of a type
    pub fn make_generic(&self) -> Self {
        match self {
            Self::Array(_, _) => Self::Array(None, None),
            Self::Boolean(_) => Self::Boolean(None),
            Self::Code(_) => Self::Code(None),
            Self::ForType(_) => Self::ForType(None),
            Self::Number(_) => Self::Number(None),
            Self::String(_) => Self::String(None),
            Self::Nothing(_) => Self::Nothing(NilSource::Generic),
            _ => self.clone(),
        }
    }

    #[must_use]
    /// Types that can't be compared with `==` or `!=`, `isEqualTo` must be used instead
    pub const fn is_not_equatable(&self) -> bool {
        matches!(self, Self::Array(..) | Self::Code(..) | Self::HashMap)
    }

    #[must_use]
    /// Types that can be compared with `==` and `!=`
    pub fn equatable() -> Vec<Self> {
        vec![
            Self::Number(None),
            Self::Boolean(None),
            Self::String(None),
            Self::Namespace,
            Self::Object,
            Self::Side,
            Self::Group,
            Self::StructuredText,
            Self::Config,
            Self::Display,
            Self::Control,
            Self::TeamMember,
            Self::Task,
            Self::DiaryRecord,
            Self::Location,
        ]
    }

    #[must_use]
    /// The value, if the set can only be one type that `==` and `!=` accept
    pub fn single_equatable(set: &IndexSet<Self>) -> Option<&Self> {
        let first = set.first()?;
        if !Self::equatable()
            .iter()
            .any(|e| std::mem::discriminant(e) == std::mem::discriminant(first))
        {
            return None;
        }
        set.iter()
            .all(|gv| std::mem::discriminant(gv) == std::mem::discriminant(first))
            .then_some(first)
    }

    #[must_use]
    /// Checks if type is a "poisoned" nil type (should not be used as input or assigned)
    pub fn is_poison_nil(&self) -> bool {
        match self {
            Self::Nothing(
                NilSource::CommandReturn
                | NilSource::FunctionReturn
                | NilSource::IfWithoutElse
                | NilSource::EmptyStack,
            )
            | Self::Assignment => true,
            Self::Array(Some(outer), _) => outer
                .iter()
                .any(|inner| inner.iter().any(|(inner, _)| inner.is_poison_nil())),
            _ => false,
        }
    }
    pub fn check_match_and_merge(sets: Vec<IndexSet<Self>>) -> (bool, IndexSet<Self>) {
        fn match_all_sets(sets: &[IndexSet<GameValue>]) -> bool {
            if sets.len() < 2 {
                return true;
            }
            for (index, s1) in sets.iter().enumerate() {
                for s2 in &sets[index + 1..] {
                    if !s1
                        .iter()
                        .any(|v1| s2.iter().any(|v2| GameValue::match_values(v1, v2)))
                    {
                        return false;
                    }
                }
            }
            true
        }
        fn merge_sets(sets: Vec<IndexSet<GameValue>>) -> IndexSet<GameValue> {
            let mut merged = IndexSet::new();
            for set in sets {
                merged.extend(set);
            }
            merged
        }
        (match_all_sets(&sets), merge_sets(sets))
    }

    #[must_use]
    /// Returns the common generic type of all array elements.
    ///
    /// If the set is empty or contains any non-array types, returns `Anything`.
    /// If array element types differ, returns `Anything`.
    pub fn get_array_value_type(set: &IndexSet<Self>) -> Self {
        let mut result: Option<Self> = None;
        for gv in set {
            match gv {
                Self::Array(Some(array_outer), _) => {
                    for outer in array_outer {
                        for (inner, _) in outer {
                            if result.is_none() {
                                result = Some(inner.make_generic());
                            } else if let Some(existing) = &result
                                && !Self::match_values(existing, inner)
                            {
                                return Self::Anything;
                            }
                        }
                    }
                }
                _ => return Self::Anything,
            }
        }
        result.unwrap_or(Self::Anything)
    }
    /// Converts a vector of `GameValues` to a string representation
    /// if it only contains a single element which is an array, it will format the array contents
    pub fn vec_to_string(vec: &[Self], depth: usize) -> String {
        fn to_string_array(value: &GameValue, depth: usize) -> String {
            if depth == 0 {
                return format!("{value}");
            }
            match value {
                GameValue::Array(Some(vec), _) => {
                    let inner_types = vec.iter().map(|outer| {
                        let types = outer
                            .iter()
                            .map(|(gv, _)| to_string_array(gv, depth - 1))
                            .collect::<Vec<_>>();
                        format!("({})", types.join(", "))
                    });
                    format!("{value}[{}]", inner_types.collect::<Vec<_>>().join(", "))
                }
                _ => format!("{value}"),
            }
        }
        if vec.len() == 1
            && let Some(gv) = vec.first()
        {
            to_string_array(gv, depth)
        } else {
            vec.iter()
                .map(Self::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        }
    }
}

impl std::fmt::Display for GameValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Self::Array(_, Some(array_type)) = self {
            return write!(f, "Array<{array_type:?}>");
        }
        write!(
            f,
            "{}",
            match self {
                Self::Anything => "Any",
                Self::Array(_, _) => "Array",
                Self::Assignment => "Assignment",
                Self::Boolean(_) => "Bool",
                Self::Code(_) => "Code",
                Self::Config => "Config",
                Self::Control => "Control",
                Self::DiaryRecord => "DiaryRecord",
                Self::Display => "Display",
                Self::ForType(_) => "ForType",
                Self::Group => "Group",
                Self::HashMap => "HashMap",
                Self::IfType => "IfType",
                Self::Location => "Location",
                Self::Namespace => "Namespace",
                Self::Number(_) => "Number",
                Self::Nothing(_) => "Nil",
                Self::Object => "Object",
                Self::ScriptHandle => "ScriptHandle",
                Self::Side => "Side",
                Self::String(_) => "String",
                Self::StructuredText => "StructuredText",
                Self::SwitchType => "SwitchType",
                Self::Task => "Task",
                Self::TeamMember => "TeamMember",
                Self::WhileType => "WhileType",
                Self::WithType => "WithType",
                Self::Flag(FlagType::FromUinamespace(_, _)) => "FromUinamespace",
                Self::Flag(FlagType::FromProfilenamespace(_, _)) => "FromProfilenamespace",
                Self::Flag(FlagType::MismatchedTypes) => "MismatchedTypes",
            }
        )
    }
}

/// Varidic cmds which will be missing wiki param matches (only affects debug logging)
const WIKI_CMDS_IGNORE_MISSING_PARAM: &[&str] = &[
    "addResources",
    "createTask",
    "ctRemoveRows",
    "format",
    "formatText",
    "getGraphValues",
    "inAreaArray",
    "inAreaArrayIndexes",
    "insert",
    "kbReact",
    "kbTell",
    "lineIntersects",
    "lineIntersectsObjs",
    "lineIntersectsSurfaces",
    "lineIntersectsWith",
    "param",
    "params",
    "ppEffectCreate",
    "set3DENAttributes",
    "set3DENMissionAttributes",
    "setAttributes",
    "setGroupId",
    "setGroupIdGlobal",
    "setPiPEffect",
    "textLogFormat",
];
