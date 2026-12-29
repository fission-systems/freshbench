use crate::{
    graph::{
        Diagnostic, Edge, ExternalReference, FunctionGraph, Node, NodeId, Options, PropertyGraph,
    },
    joern_calls::{CallKind, CallLayout, Operand, unresolved_full_name},
    joern_operators::binary_operator,
    lexer::integer_truth,
    normalize,
    syntax::*,
};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

fn literal_truth(condition: &Expr) -> Option<bool> {
    match &condition.kind {
        ExprKind::Identifier(value) if value == "true" => Some(true),
        ExprKind::Identifier(value) if value == "false" => Some(false),
        ExprKind::Literal(value) => match value.as_str() {
            "true" => Some(true),
            "false" => Some(false),
            value => integer_truth(value),
        },
        _ => None,
    }
}

#[derive(Default)]
struct Fragment {
    entry: Option<NodeId>,
    edges: Vec<[NodeId; 2]>,
    fringe: Vec<NodeId>,
    breaks: Vec<NodeId>,
    continues: Vec<NodeId>,
    labels: HashMap<String, NodeId>,
    cases: Vec<(NodeId, bool)>,
    jumps: Vec<(NodeId, String)>,
}

impl Fragment {
    fn single(node: NodeId) -> Self {
        Self {
            entry: Some(node),
            fringe: vec![node],
            ..Self::default()
        }
    }
    fn empty(&self) -> bool {
        self.entry.is_none()
            && self.edges.is_empty()
            && self.fringe.is_empty()
            && self.labels.is_empty()
            && self.jumps.is_empty()
    }
    fn append(mut self, other: Self) -> Self {
        if other.empty() {
            return self;
        }
        if self.empty() {
            return other;
        }
        self.edges.extend(other.edges);
        if let Some(target) = other.entry {
            self.edges
                .extend(self.fringe.iter().map(|&source| [source, target]));
        }
        self.fringe = other.fringe;
        self.breaks.extend(other.breaks);
        self.continues.extend(other.continues);
        self.labels.extend(other.labels);
        self.cases.extend(other.cases);
        self.jumps.extend(other.jumps);
        self
    }
    fn combine(parts: impl IntoIterator<Item = Self>) -> Self {
        let mut result = Self::default();
        for part in parts {
            result.edges.extend(part.edges);
            result.breaks.extend(part.breaks);
            result.continues.extend(part.continues);
            result.labels.extend(part.labels);
            result.cases.extend(part.cases);
            result.jumps.extend(part.jumps);
        }
        result
    }
}

/// Canonical parser declarations consumed by bounded call lookup.
pub struct CallBindings<'a> {
    pub methods: &'a HashMap<String, Vec<&'a Function>>,
    pub known_types: &'a HashSet<String>,
}

struct Builder<'a> {
    source: &'a str,
    filename: &'a str,
    cpp: bool,
    graph: PropertyGraph,
    scopes: Vec<HashMap<String, (NodeId, String)>>,
    /// Names declared in enclosing `for` initializers. c2cpg pops their scope
    /// before the condition, but CDT still resolves them there, so they are
    /// never function references.
    for_initializer_names: Vec<Vec<String>>,
    functions: &'a HashSet<String>,
    methods: &'a HashMap<String, Vec<&'a Function>>,
    known_types: &'a HashSet<String>,
    function_pointers: HashSet<NodeId>,
    closures: HashMap<NodeId, Closure>,
    inherited_bindings: HashMap<String, String>,
    inherited_closures: HashMap<String, Closure>,
    implicit_fields: HashMap<String, String>,
    member_cv_qualified: bool,
    lambda: bool,
    method_full_name: &'a str,
    method_scope: String,
    class_specialization: Option<usize>,
    diagnostics: Vec<Diagnostic>,
    diagnostic_spans: bool,
    try_depth: usize,
    joern_loop_conditions: bool,
    joern_cpp_control_flow: bool,
}

pub fn build(
    function: &Function,
    source: &str,
    filename: &str,
    known_functions: &HashSet<String>,
    cpp: bool,
    bindings: &CallBindings<'_>,
    options: &Options,
) -> (FunctionGraph, Vec<Diagnostic>) {
    let mut builder = Builder {
        source,
        filename,
        cpp,
        graph: PropertyGraph::default(),
        scopes: vec![HashMap::new()],
        for_initializer_names: Vec::new(),
        functions: known_functions,
        methods: bindings.methods,
        known_types: bindings.known_types,
        function_pointers: HashSet::new(),
        closures: HashMap::new(),
        inherited_bindings: function.inherited_bindings.iter().cloned().collect(),
        inherited_closures: function.inherited_closures.iter().cloned().collect(),
        implicit_fields: function.implicit_fields.iter().cloned().collect(),
        member_cv_qualified: function.member_cv_qualified,
        lambda: function.lambda,
        method_full_name: &function.full_name,
        class_specialization: function.class_specialization,
        method_scope: if function.extern_c {
            String::new()
        } else {
            function
                .full_name
                .split(':')
                .next()
                .unwrap_or("")
                .rsplit_once('.')
                .map(|(scope, _)| scope.to_string())
                .unwrap_or_default()
        },
        diagnostics: Vec::new(),
        diagnostic_spans: options.diagnostic_spans,
        try_depth: 0,
        joern_loop_conditions: options.joern_loop_conditions,
        joern_cpp_control_flow: options.joern_cpp_control_flow,
    };
    let entry = builder.node("METHOD", &function.span, Some(&function.name), None);
    let exit = builder.node("METHOD_RETURN", &function.span, None, Some("RET"));
    builder.graph.nodes[exit as usize].type_name = Some(function.return_type.clone());
    if let Some(owner) = &function.implicit_this {
        let id = builder.node(
            "METHOD_PARAMETER_IN",
            &function.span,
            Some("this"),
            Some("this"),
        );
        builder.graph.nodes[id as usize].type_name = Some(owner.clone());
        builder.ast(entry, id, None);
        builder.scopes[0].insert("this".into(), (id, owner.clone()));
    }
    let mut parameters: Vec<_> = function.parameters.iter().collect();
    if options.joern_knr_parameters && parameters.iter().any(|parameter| parameter.knr.is_some()) {
        // ICASTKnRFunctionDeclarator.getParameterDeclarations: `int a, b;`
        // is one parameter named `a`, and an undeclared name is not one.
        parameters.retain(|parameter| parameter.knr == Some(KnrParameter::First));
        parameters.sort_by_key(|parameter| parameter.span.start);
    }
    let mut last_parameter = None;
    for parameter in parameters {
        if parameter.type_name == "..." && parameter.name == "..." {
            // setVariadic marks the last named parameter instead of creating
            // one for the ellipsis; `f(...)` has no parameter at all.
            if let Some(id) = last_parameter {
                builder.graph.nodes[id as usize].code.push_str("...");
            }
            continue;
        }
        let id = builder.node(
            "METHOD_PARAMETER_IN",
            &parameter.span,
            (!parameter.name.is_empty()).then_some(parameter.name.as_str()),
            None,
        );
        last_parameter = Some(id);
        builder.graph.nodes[id as usize].type_name = Some(parameter.type_name.clone());
        if parameter.function_pointer {
            builder.function_pointers.insert(id);
        }
        builder.ast(entry, id, None);
        if !function.lambda {
            builder.scopes[0].insert(parameter.name.clone(), (id, parameter.type_name.clone()));
        }
    }
    let mut initializers = Fragment::default();
    for initialization in &function.constructor_initializers {
        let id = builder.node(
            "CALL",
            &initialization.span,
            Some("<operator>.fieldInitialization"),
            None,
        );
        builder.ast(entry, id, None);
        let target = Expr {
            kind: ExprKind::Member {
                base: Box::new(Expr {
                    kind: ExprKind::Identifier("this".into()),
                    span: initialization.member_span.clone(),
                }),
                name: initialization.member.clone(),
                indirect: true,
            },
            span: initialization.member_span.clone(),
        };
        let target_flow = builder.expression(&target, id, Some(1));
        let value_flow = builder.expression(&initialization.value, id, Some(2));
        initializers = initializers
            .append(target_flow)
            .append(value_flow)
            .append(Fragment::single(id));
    }
    let body = if matches!(function.body.kind, StmtKind::Empty) {
        // Function declarations still have a body container in Joern's CPG.
        let block = builder.node("BLOCK", &Span::default(), None, Some(""));
        builder.graph.nodes[block as usize].type_name = Some("ANY".into());
        builder.ast(entry, block, None);
        Fragment::default()
    } else {
        builder.statement(&function.body, entry, false)
    };
    if function.lambda || function.is_static {
        let modifier = builder.node("MODIFIER", &Span::default(), None, Some(""));
        builder.ast(entry, modifier, None);
    }
    builder.ast(entry, exit, None);
    let mut flow = Fragment::single(entry)
        .append(initializers)
        .append(body)
        .append(Fragment::single(exit));
    for (source, target) in &flow.jumps {
        if target == "*" {
            // every label, in source order (node ids follow it): HashMap
            // iteration order differs between maps and runs, and the edge order
            // decides the normalized CFG's block order
            let mut targets: Vec<NodeId> = flow.labels.values().copied().collect();
            targets.sort_unstable();
            flow.edges
                .extend(targets.into_iter().map(|id| [*source, id]));
        } else if let Some(&id) = flow.labels.get(target) {
            flow.edges.push([*source, id]);
        }
        // Joern leaves an unresolved goto without an outgoing edge. Its
        // missing-label message is logging, rather than a parse failure.
    }
    let mut seen = HashSet::new();
    for [source, target] in flow.edges {
        if seen.insert((source, target)) {
            builder.edge(source, target, "CFG", None);
        }
    }
    builder.finish_cfg_statement_kinds();
    let cfg = normalize::normalize(&builder.graph);
    let graph = FunctionGraph {
        name: function.name.clone(),
        fullname: function.full_name.clone(),
        filename: filename.into(),
        return_type: function.return_type.clone(),
        signature: function.signature.clone(),
        start_line: function.span.line as i64,
        end_line: function.span.end_line as i64,
        cpg: builder.graph,
        cfg,
        ddg: None,
        ddg_projection: None,
        ddg_view: None,
        reaching_definitions: None,
    };
    (graph, builder.diagnostics)
}

impl Builder<'_> {
    fn code(&self, span: &Span) -> &str {
        self.source.get(span.start..span.end).unwrap_or("")
    }
    fn node(&mut self, kind: &str, span: &Span, name: Option<&str>, code: Option<&str>) -> NodeId {
        let id = self.graph.nodes.len() as NodeId;
        self.graph.nodes.push(Node {
            id,
            kind: kind.into(),
            code: match code {
                // A control structure's CODE joins already shortened parts.
                Some(code) if kind == "CONTROL_STRUCTURE" => code.into(),
                _ => shorten_code(code.unwrap_or_else(|| self.code(span))).into(),
            },
            name: name.map(str::to_string),
            method_full_name: (kind == "CALL")
                .then(|| {
                    name.filter(|name| {
                        !self.cpp
                            || name.starts_with("<operator>.")
                            || name.starts_with("<operators>.")
                    })
                })
                .flatten()
                .map(str::to_string),
            external_ref: None,
            cfg_nop: matches!(kind, "METHOD" | "METHOD_RETURN" | "METHOD_REF").then_some(true),
            type_name: match kind {
                "BLOCK" => Some("void".into()),
                "CALL" => Some("ANY".into()),
                _ => None,
            },
            line: span.line as i64,
            column: span.column,
            start_byte: span.start,
            end_byte: span.end,
        });
        id
    }
    fn edge(&mut self, source: NodeId, target: NodeId, kind: &str, label: Option<String>) {
        self.graph.edges.push(Edge {
            source,
            target,
            kind: kind.into(),
            label,
        });
    }
    fn ast(&mut self, parent: NodeId, child: NodeId, argument: Option<usize>) {
        self.edge(parent, child, "AST", None);
        if let Some(argument) = argument {
            self.edge(parent, child, "ARGUMENT", Some(argument.to_string()));
        }
    }
    fn binding(&self, name: &str) -> Option<&(NodeId, String)> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }
    fn identifier(
        &mut self,
        name: &str,
        span: &Span,
        parent: NodeId,
        argument: Option<usize>,
    ) -> NodeId {
        self.identifier_node(name, span, parent, argument, true)
    }

    /// A scope qualifier names a class or namespace, so it is never a function
    /// reference, even when it spells the constructor of the enclosing class.
    fn identifier_node(
        &mut self,
        name: &str,
        span: &Span,
        parent: NodeId,
        argument: Option<usize>,
        may_reference_function: bool,
    ) -> NodeId {
        let binding = self.binding(name).cloned();
        let known_function = may_reference_function
            && binding.is_none()
            && !self.inherited_bindings.contains_key(name)
            && !self
                .for_initializer_names
                .iter()
                .any(|names| names.iter().any(|n| n == name))
            && self.functions.contains(name);
        let expected_signature = (known_function && self.cpp)
            .then(|| {
                let argument = argument?;
                let fullname = self.graph.nodes[parent as usize]
                    .method_full_name
                    .as_deref()?;
                function_pointer_parameter(fullname, argument)
            })
            .flatten();
        let reference = known_function
            .then(|| {
                self.resolve_method_reference(name, expected_signature.as_deref())
                    .map(|method| (method.full_name.clone(), method.return_type.clone()))
            })
            .flatten();
        let kind = if known_function && (!self.cpp || reference.is_some()) {
            "METHOD_REF"
        } else {
            "IDENTIFIER"
        };
        let id = self.node(kind, span, Some(name), Some(name));
        self.ast(parent, id, argument);
        if let Some((target, type_name)) = binding {
            self.graph.nodes[id as usize].type_name = Some(type_name);
            self.edge(id, target, "REF", None);
        } else if kind == "METHOD_REF"
            && let Some((fullname, return_type)) = reference
        {
            let node = &mut self.graph.nodes[id as usize];
            node.method_full_name = Some(fullname.clone());
            node.type_name = Some(return_type);
            if fullname == self.method_full_name {
                self.edge(id, 0, "REF", None);
            } else {
                node.external_ref = Some(ExternalReference {
                    method_full_name: fullname,
                    node: 0,
                });
            }
        } else if let Some(type_name) = self.inherited_bindings.get(name) {
            self.graph.nodes[id as usize].type_name = Some(type_name.clone());
        } else if self.implicit_fields.contains_key(name)
            && let Some(owner) = self.this_owner()
        {
            // CDT's non-cv-qualified member owner loses namespace/class
            // qualification. syntheticThisAccess rejects that scope match.
            self.graph.nodes[id as usize].type_name =
                Some(format!("{}*", owner.rsplit('.').next().unwrap()));
        } else if kind == "IDENTIFIER" && (self.lambda || self.cpp && known_function) {
            self.graph.nodes[id as usize].type_name = Some("ANY".into());
        }
        id
    }
    fn resolve_method_reference(&self, name: &str, signature: Option<&str>) -> Option<&Function> {
        let qualified = name.trim_start_matches("::").replace("::", ".");
        let scoped = (self.cpp && !name.contains("::") && !self.method_scope.is_empty())
            .then(|| format!("{}.{}", self.method_scope, name));
        for key in scoped.iter().chain(std::iter::once(&qualified)) {
            let Some(methods) = self.methods.get(key) else {
                continue;
            };
            let specialization = self.specialization_for_lookup(key);
            let candidates: Vec<_> = methods
                .iter()
                .copied()
                .filter(|method| method.class_specialization == specialization)
                .filter(|method| {
                    signature.is_none_or(|signature| {
                        method
                            .full_name
                            .rsplit_once(':')
                            .is_some_and(|(_, bound)| bound == signature)
                    })
                })
                .collect();
            if candidates.is_empty()
                && methods
                    .iter()
                    .all(|m| m.class_specialization != specialization)
            {
                continue;
            }
            let first = candidates.first()?;
            if candidates.iter().all(|method| {
                method.full_name == first.full_name && method.return_type == first.return_type
            }) {
                return Some(first);
            }
            // Without a call argument list, an overloaded name has no unique
            // binding. Keep the reference node without inventing a target.
            return None;
        }
        None
    }
    fn declaration_identifier(
        &mut self,
        declaration: &Declaration,
        parent: NodeId,
        argument: usize,
    ) -> NodeId {
        let declarator = self.code(&declaration.span);
        if declarator.trim_start().starts_with('(') {
            let (tokens, _) = crate::lexer::lex_preprocessed(declarator, true);
            let token = |index: usize| {
                tokens
                    .get(index)
                    .map(|token| &declarator[token.span.start..token.span.end])
            };
            if token(0) == Some("(") && matches!(token(1), Some("*" | "&" | "&&")) {
                // AstForInitializer visits the outer declarator's empty NAME,
                // while binding resolution still recovers the nested symbol.
                // Its CODE is explicitly empty and has no source location.
                let id =
                    self.identifier(&declaration.name, &Span::default(), parent, Some(argument));
                self.graph.nodes[id as usize].code.clear();
                return id;
            }
        }
        if declaration.nested_declarator {
            // `T (x) = v`, including CDT's reading of `LOBYTE(x) = v`, takes
            // the same path: nameForIdentifier resolves the outer
            // declarator's empty name to the nested variable's binding.
            let id = self.identifier(&declaration.name, &Span::default(), parent, Some(argument));
            self.graph.nodes[id as usize].code.clear();
            return id;
        }
        if declaration.is_typedef {
            let id = self.node(
                "IDENTIFIER",
                &declaration.span,
                Some(&declaration.name),
                Some(&declaration.name),
            );
            self.graph.nodes[id as usize].type_name = Some(declaration.name.clone());
            self.ast(parent, id, Some(argument));
            return id;
        }
        let mut span = declaration.span.clone();
        // A declarator starts at its pointer/reference operators, while CDT's
        // generated initializer LHS identifier starts at the declared name.
        if let Some(offset) =
            self.code(&span)
                .match_indices(&declaration.name)
                .find_map(|(offset, _)| {
                    let code = self.code(&span);
                    let word = |c: char| c == '_' || c.is_alphanumeric();
                    let before = code[..offset].chars().next_back();
                    let after = code[offset + declaration.name.len()..].chars().next();
                    (!before.is_some_and(word) && !after.is_some_and(word)).then_some(offset)
                })
        {
            let prefix = &self.code(&span)[..offset];
            let newlines = prefix.bytes().filter(|&byte| byte == b'\n').count();
            span.line += newlines;
            span.column = prefix
                .rsplit_once('\n')
                .map_or(span.column + offset, |(_, tail)| tail.len() + 1);
            span.start += offset;
            span.end = span.start + declaration.name.len();
            span.end_line = span.line;
        }
        self.identifier(&declaration.name, &span, parent, Some(argument))
    }
    fn this_owner(&self) -> Option<&String> {
        self.binding("this")
            .map(|(_, ty)| ty)
            .or_else(|| self.inherited_bindings.get("this"))
    }
    fn implicit_field_scope_matches(&self) -> bool {
        self.this_owner()
            .is_some_and(|owner| !owner.contains('.') || self.member_cv_qualified)
    }
    fn finish_cfg_statement_kinds(&mut self) {
        let mut parents = vec![None; self.graph.nodes.len()];
        for edge in &self.graph.edges {
            if edge.kind == "AST" {
                parents[edge.target as usize] = Some(edge.source);
            }
        }
        for id in 0..self.graph.nodes.len() {
            if self.graph.nodes[id].kind != "METHOD_REF" {
                continue;
            }
            let Some(mut expression) = parents[id] else {
                continue;
            };
            // parentExpression skips generic member-access calls. Compute it
            // after generated macro CODE and every AST edge are finalized.
            while self.graph.nodes[expression as usize].kind == "CALL"
                && matches!(
                    self.graph.nodes[expression as usize].name.as_deref(),
                    Some(
                        "<operator>.memberAccess"
                            | "<operator>.indirectComputedMemberAccess"
                            | "<operator>.indirectMemberAccess"
                            | "<operator>.computedMemberAccess"
                            | "<operator>.indirection"
                            | "<operator>.addressOf"
                            | "<operator>.fieldAccess"
                            | "<operator>.indirectFieldAccess"
                            | "<operator>.indexAccess"
                            | "<operator>.indirectIndexAccess"
                            | "<operator>.pointerShift"
                            | "<operator>.getElementPtr"
                    )
                )
            {
                let Some(parent) = parents[expression as usize] else {
                    break;
                };
                expression = parent;
            }
            // Literal newlines in Joern's DOT label are split before lifting.
            // A split METHOD_REF label therefore loses its FUNC_START marker.
            let multiline = [id, expression as usize].into_iter().any(|node| {
                let code = &self.graph.nodes[node].code;
                let limit = if code.encode_utf16().count() > 50 {
                    47
                } else {
                    50
                };
                code.encode_utf16().take(limit).any(|c| c == b'\n' as u16)
            });
            self.graph.nodes[id].cfg_nop = Some(!multiline);
        }
    }
    fn unsupported(&mut self, span: &Span, message: &str) {
        self.diagnostics.push(Diagnostic {
            filename: self.filename.into(),
            line: span.line,
            column: span.column,
            severity: "error".into(),
            message: message.into(),
            span: self
                .diagnostic_spans
                .then_some(crate::graph::DiagnosticSpan {
                    start_byte: span.start,
                    end_byte: span.end,
                }),
        });
    }
    fn control(&mut self, statement: &Stmt, parent: NodeId, name: &str) -> NodeId {
        let short = |span: &Span| shorten_code(self.code(span));
        let code = match &statement.kind {
            StmtKind::If { condition, .. } => Some(format!("if ({})", short(&condition.span))),
            StmtKind::While { condition, .. } => {
                Some(format!("while ({})", short(&condition.span)))
            }
            StmtKind::Switch { condition, .. } => {
                Some(format!("switch({})", short(&condition.span)))
            }
            StmtKind::For {
                initializer,
                condition,
                update,
                ..
            } => Some(format!(
                "for ({}{};{})",
                // The initializer statement is shortened with its semicolon,
                // and keeps the white space before it: `for (i = 0 ;i;i++)`.
                initializer.as_ref().map_or(";".into(), |x| {
                    let code = self.code(&x.span).trim_end_matches(';');
                    let rest = self.source.get(x.span.end..).unwrap_or("");
                    let space = &rest[..rest.len() - rest.trim_start().len()];
                    let space = if rest[space.len()..].starts_with(';') {
                        space
                    } else {
                        ""
                    };
                    shorten_code(&format!("{code}{space};")).into_owned()
                }),
                condition
                    .as_ref()
                    .map(|x| short(&x.span))
                    .unwrap_or_default(),
                update.as_ref().map(|x| short(&x.span)).unwrap_or_default(),
            )),
            StmtKind::Try { .. } if name == "TRY" => Some("try".into()),
            StmtKind::Throw(expression) => Some(
                expression
                    .as_ref()
                    // The whole throw expression is one shortened CODE.
                    .map(|expression| {
                        let code = format!("throw {}", self.code(&expression.span));
                        shorten_code(&code).into_owned()
                    })
                    .unwrap_or_else(|| "throw".into()),
            ),
            _ => None,
        };
        let id = self.node(
            "CONTROL_STRUCTURE",
            &statement.span,
            Some(name),
            code.as_deref(),
        );
        self.ast(parent, id, None);
        id
    }
    fn expression(
        &mut self,
        expression: &Expr,
        parent: NodeId,
        argument: Option<usize>,
    ) -> Fragment {
        let span = &expression.span;
        match &expression.kind {
            ExprKind::Bracketed(inner) if is_expression_list(inner) => {
                let id = self.node("CALL", span, Some("<operator>.bracketedPrimary"), None);
                self.ast(parent, id, argument);
                self.expression(inner, id, Some(1))
                    .append(Fragment::single(id))
            }
            ExprKind::Bracketed(inner) => self.expression(inner, parent, argument),
            ExprKind::Generated { expression, code } => {
                let root = self.graph.nodes.len();
                let flow = self.expression(expression, parent, argument);
                if let Some(node) = self.graph.nodes.get_mut(root) {
                    node.code.clone_from(code);
                }
                flow
            }
            ExprKind::MacroCall { .. } => self.macro_call(expression, parent, argument),
            ExprKind::Identifier(name)
                if self.cpp
                    && self.binding(name).is_none()
                    && !self.inherited_bindings.contains_key(name)
                    && self.implicit_fields.contains_key(name)
                    && self.implicit_field_scope_matches() =>
            {
                let id = self.node(
                    "CALL",
                    span,
                    Some("<operator>.indirectFieldAccess"),
                    Some(&format!("this->{name}")),
                );
                self.ast(parent, id, argument);
                let this = self.identifier("this", span, id, Some(1));
                // Type recovery gives the generated this expression a pointer
                // to its owner, while the implicit parameter keeps owner type.
                let owner = self.this_owner();
                self.graph.nodes[this as usize].type_name =
                    owner.map(|ty| format!("{}*", ty.trim_end_matches('*')));
                let field = self.node("FIELD_IDENTIFIER", span, Some(name), Some(name));
                self.ast(id, field, Some(2));
                Fragment::single(this)
                    .append(Fragment::single(field))
                    .append(Fragment::single(id))
            }
            ExprKind::Identifier(name) if self.cpp && name.contains("::") => {
                let names: Vec<_> = name.split("::").filter(|name| !name.is_empty()).collect();
                let Some((&member, qualifier)) = names.split_last() else {
                    return Fragment::default();
                };
                let id = self.node("CALL", span, Some("<operator>.fieldAccess"), None);
                self.ast(parent, id, argument);
                let owner = if qualifier.is_empty() {
                    let literal = self.node("LITERAL", span, None, Some("<global>"));
                    self.ast(id, literal, Some(1));
                    Fragment::single(literal)
                } else {
                    self.qualified_owner(qualifier, span, id, Some(1))
                };
                let field = self.node("FIELD_IDENTIFIER", span, Some(member), Some(member));
                self.ast(id, field, Some(2));
                owner
                    .append(Fragment::single(field))
                    .append(Fragment::single(id))
            }
            ExprKind::Identifier(name) => {
                Fragment::single(self.identifier(name, span, parent, argument))
            }
            ExprKind::TypeSpecifier { code, type_name } => {
                // A declaration specifier is not an IASTIdExpression, so
                // Joern never turns it into a function reference.
                let id = self.node("IDENTIFIER", span, Some(code), Some(code));
                self.graph.nodes[id as usize].type_name = Some(type_name.clone());
                self.ast(parent, id, argument);
                Fragment::single(id)
            }
            ExprKind::Literal(value) => {
                let id = self.node("LITERAL", span, None, Some(value));
                self.ast(parent, id, argument);
                Fragment::single(id)
            }
            ExprKind::Lambda(closure) => {
                let id = self.node("METHOD_REF", span, None, None);
                self.graph.nodes[id as usize].method_full_name = Some(closure.full_name.clone());
                self.graph.nodes[id as usize].type_name = Some(closure.full_name.clone());
                self.ast(parent, id, argument);
                Fragment::single(id)
            }
            ExprKind::Assembly(code) => {
                let id = self.node("UNKNOWN", span, None, Some(code));
                self.ast(parent, id, argument);
                Fragment::single(id)
            }
            ExprKind::Problem(code) => {
                let id = self.node("UNKNOWN", span, None, Some(code));
                self.ast(parent, id, argument);
                Fragment::single(id)
            }
            ExprKind::ArrayInitializer(expressions) => {
                let id = self.node("CALL", span, Some("<operator>.arrayInitializer"), None);
                self.ast(parent, id, argument);
                let mut flow = Fragment::default();
                for (position, expression) in expressions.iter().take(1000).enumerate() {
                    flow = flow.append(self.expression(expression, id, Some(position + 1)));
                }
                if expressions.len() > 1000 {
                    let placeholder =
                        self.node("LITERAL", span, None, Some("<too-many-initializers>"));
                    self.ast(id, placeholder, Some(1000));
                    flow = flow.append(Fragment::single(placeholder));
                }
                flow.append(Fragment::single(id))
            }
            ExprKind::Unary {
                op,
                argument: operand,
                postfix,
            } => {
                let name = if type_id_operand(operand) {
                    "<operator>.sizeOf"
                } else {
                    unary_operator(op, *postfix)
                };
                let id = self.node("CALL", span, Some(name), None);
                self.ast(parent, id, argument);
                let operand_flow = self.expression(operand, id, Some(1));
                if self.cpp && op == "noexcept" && !self.joern_cpp_control_flow {
                    // The operand is still represented in the AST, but C++
                    // does not evaluate it and its effects cannot enter the CFG.
                    Fragment::single(id)
                } else {
                    operand_flow.append(Fragment::single(id))
                }
            }
            ExprKind::Binary { .. } => self.binary_expression(expression, parent, argument),
            ExprKind::Conditional {
                condition,
                consequence,
                alternative,
            } => {
                let id = self.node("CALL", span, Some("<operator>.conditional"), None);
                self.ast(parent, id, argument);
                let condition = self.expression(condition, id, Some(1));
                let yes = self.expression(consequence, id, Some(2));
                let no = self.expression(alternative, id, Some(3));
                let entry = condition.entry;
                let mut fringe = if yes.entry.is_some() {
                    yes.fringe.clone()
                } else {
                    condition.fringe.clone()
                };
                fringe.extend(if no.entry.is_some() {
                    &no.fringe
                } else {
                    &condition.fringe
                });
                let mut edges = Vec::new();
                for target in [yes.entry, no.entry].into_iter().flatten() {
                    edges.extend(condition.fringe.iter().map(|&source| [source, target]));
                }
                let mut result = Fragment::combine([condition, yes, no]);
                result.entry = entry;
                result.fringe = fringe;
                result.edges.extend(edges);
                result.append(Fragment::single(id))
            }
            ExprKind::Call { callee, arguments } => {
                let closure = self.closure_for_expression(callee).cloned();
                let member_pointer = self.cpp && member_pointer_expression(callee);
                let pointer = closure.is_none()
                    && !member_pointer
                    && match &callee.kind {
                        ExprKind::Identifier(name) => self.binding(name).is_some_and(|(id, ty)| {
                            ty.contains('*') || self.function_pointers.contains(id)
                        }),
                        ExprKind::Member { .. } => !self.cpp,
                        _ => !self.cpp || self.pointer_call_expression(callee),
                    };
                let unresolved_operator = self.cpp
                    && closure.is_none()
                    && !pointer
                    && !matches!(
                        callee.kind,
                        ExprKind::Identifier(_) | ExprKind::Member { .. }
                    );
                let name = if closure.is_some() || unresolved_operator {
                    "<operator>()"
                } else if pointer {
                    "<operator>.pointerCall"
                } else {
                    match &callee.kind {
                        ExprKind::Identifier(name) if self.cpp => cpp_call_leaf(name),
                        ExprKind::Identifier(name) => name.as_str(),
                        ExprKind::Member { name, .. } if self.cpp => cpp_call_leaf(name),
                        ExprKind::Member { name, .. } => name.as_str(),
                        _ => "<operator>.pointerCall",
                    }
                };
                let resolved = (!pointer && closure.is_none() && !unresolved_operator)
                    .then(|| self.resolve_call(callee, arguments))
                    .flatten()
                    .map(|method| {
                        (
                            method.full_name.clone(),
                            if self.cpp {
                                method.binding_return_type.clone()
                            } else {
                                method.return_type.clone()
                            },
                            method.is_virtual,
                        )
                    });
                let kind = if pointer {
                    CallKind::Pointer
                } else if closure.is_some() {
                    CallKind::Closure
                } else if unresolved_operator {
                    CallKind::UnresolvedExpression
                } else if self.cpp && matches!(callee.kind, ExprKind::Member { .. }) {
                    match &resolved {
                        Some((_, _, is_virtual)) => CallKind::ResolvedMember {
                            is_virtual: *is_virtual,
                        },
                        None if self.member_binding_is_opaque(callee) => CallKind::OpaqueMember,
                        None => CallKind::UnresolvedMember,
                    }
                } else {
                    CallKind::Named
                };
                let layout = CallLayout::for_kind(kind);
                let id = self.node("CALL", span, Some(name), None);
                if let Some(closure) = &closure {
                    self.graph.nodes[id as usize].method_full_name = Some(format!(
                        "<operator>():{}({})",
                        closure.return_type,
                        closure.parameter_types.join(","),
                    ));
                    self.graph.nodes[id as usize].type_name = Some(closure.return_type.clone());
                } else if let Some((fullname, return_type, _)) = resolved {
                    self.graph.nodes[id as usize].method_full_name = Some(fullname);
                    self.graph.nodes[id as usize].type_name = Some(return_type);
                } else if self.cpp
                    && !pointer
                    && kind != CallKind::OpaqueMember
                    && self.graph.nodes[id as usize].method_full_name.is_none()
                {
                    // Our parser also lowers CDT's distinct new-expression
                    // class to a synthetic Call. Its canonical intrinsic
                    // identity is already supplied by node(); it is not an
                    // unresolved source-level function call.
                    self.graph.nodes[id as usize].method_full_name =
                        Some(unresolved_full_name(name, arguments.len()));
                }
                self.ast(parent, id, argument);
                // createCallAst shares a base/receiver AST: lower the selected
                // expression exactly once, and attach both edges to its root.
                // Root identity comes from the AST edge, not allocation order.
                let operand = match layout.operand {
                    Operand::None => None,
                    Operand::Callee => Some(callee.as_ref()),
                    Operand::MemberBase => match &callee.kind {
                        ExprKind::Member { base, .. } => Some(base.as_ref()),
                        _ => unreachable!("member layout requires a member callee"),
                    },
                };
                let mut flow = Fragment::default();
                if let Some(operand) = operand {
                    let start = self.graph.edges.len();
                    flow = self.expression(operand, id, layout.base_index());
                    if layout.receiver {
                        let mut roots = self.graph.edges[start..]
                            .iter()
                            .filter(|edge| edge.kind == "AST" && edge.source == id)
                            .map(|edge| edge.target);
                        let root = roots.next();
                        if root.is_none() || roots.next().is_some() {
                            self.unsupported(span, "call receiver has no unique AST root");
                        } else if let Some(root) = root {
                            self.edge(id, root, "RECEIVER", None);
                        }
                    }
                }
                for (position, argument) in arguments.iter().enumerate() {
                    flow = flow.append(self.expression(argument, id, Some(position + 1)));
                }
                flow.append(Fragment::single(id))
            }
            ExprKind::Member {
                base,
                name,
                indirect,
            } => {
                let operator = if *indirect {
                    "<operator>.indirectFieldAccess"
                } else {
                    "<operator>.fieldAccess"
                };
                let id = self.node("CALL", span, Some(operator), None);
                self.ast(parent, id, argument);
                let base = self.expression(base, id, Some(1));
                let field = self.node("FIELD_IDENTIFIER", span, Some(name), Some(name));
                self.ast(id, field, Some(2));
                base.append(Fragment::single(field))
                    .append(Fragment::single(id))
            }
            ExprKind::Index { base, index } => {
                let id = self.node("CALL", span, Some("<operator>.indirectIndexAccess"), None);
                self.ast(parent, id, argument);
                self.expression(base, id, Some(1))
                    .append(self.expression(index, id, Some(2)))
                    .append(Fragment::single(id))
            }
            ExprKind::Cast {
                type_name,
                argument: operand,
            } => {
                let id = self.node("CALL", span, Some("<operator>.cast"), None);
                self.ast(parent, id, argument);
                let mut type_span = span.clone();
                let raw = self.code(span);
                let prefix = if raw.starts_with('(') {
                    Some(1)
                } else if [
                    "static_cast",
                    "reinterpret_cast",
                    "const_cast",
                    "dynamic_cast",
                ]
                .iter()
                .any(|cast| raw.starts_with(cast))
                {
                    raw.find('<').map(|index| index + 1)
                } else {
                    None
                };
                if let Some(prefix) = prefix {
                    let offset = prefix + raw[prefix..].len() - raw[prefix..].trim_start().len();
                    type_span.start += offset;
                    type_span.line += raw[..offset].bytes().filter(|&byte| byte == b'\n').count();
                    type_span.column = raw[..offset]
                        .rfind('\n')
                        .map_or(span.column + offset, |newline| offset - newline);
                }
                let type_code = self.cast_type_code(span).unwrap_or(type_name).to_string();
                let ty = self.node("UNKNOWN", &type_span, None, Some(&type_code));
                self.ast(id, ty, Some(1));
                Fragment::single(ty)
                    .append(self.expression(operand, id, Some(2)))
                    .append(Fragment::single(id))
            }
            ExprKind::List(expressions) => {
                let id = self.node("CALL", span, Some("<operator>.expressionList"), None);
                self.ast(parent, id, argument);
                let mut flow = Fragment::default();
                for (index, expression) in expressions.iter().enumerate() {
                    flow = flow.append(self.expression(expression, id, Some(index + 1)));
                }
                flow.append(Fragment::single(id))
            }
            ExprKind::Block(expressions) => {
                self.expression_block(expressions, span, parent, argument)
            }
            ExprKind::Statement(statement) => {
                let before = self.graph.nodes.len();
                let flow = self.statement(statement, parent, false);
                if self.graph.nodes.len() != before
                    && let Some(argument) = argument
                {
                    self.edge(
                        parent,
                        before as NodeId,
                        "ARGUMENT",
                        Some(argument.to_string()),
                    );
                }
                flow
            }
            ExprKind::Unknown(text) if text.is_empty() => Fragment::default(),
            ExprKind::Unknown(_) => {
                self.unsupported(span, "unsupported expression; CFG parity is unverified");
                let id = self.node("UNKNOWN", span, None, None);
                self.ast(parent, id, argument);
                Fragment::single(id)
            }
        }
    }
    fn binary_expression(
        &mut self,
        expression: &Expr,
        parent: NodeId,
        argument: Option<usize>,
    ) -> Fragment {
        enum Task<'a> {
            Lower(&'a Expr, NodeId, Option<usize>),
            Join(NodeId, bool),
        }

        // Left-associated expressions can be thousands of nodes deep in
        // decompiler output. Keep the recursive conversion's preorder node
        // creation and postorder CFG joins without consuming the worker stack.
        let mut tasks = vec![Task::Lower(expression, parent, argument)];
        let mut fragments = Vec::new();
        while let Some(task) = tasks.pop() {
            match task {
                Task::Lower(expression, parent, argument) => {
                    if let ExprKind::Binary { op, left, right } = &expression.kind {
                        let name = if op == "," {
                            "<operator>.expressionList"
                        } else {
                            binary_operator(op)
                        };
                        let id = self.node("CALL", &expression.span, Some(name), None);
                        self.ast(parent, id, argument);
                        tasks.push(Task::Join(id, op == "&&" || op == "||"));
                        tasks.push(Task::Lower(right, id, Some(2)));
                        tasks.push(Task::Lower(left, id, Some(1)));
                    } else {
                        fragments.push(self.expression(expression, parent, argument));
                    }
                }
                Task::Join(id, short_circuit) => {
                    let right = fragments.pop().unwrap();
                    let left = fragments.pop().unwrap();
                    let flow = if short_circuit {
                        let entry = left.entry;
                        let mut fringe = left.fringe.clone();
                        fringe.extend(&right.fringe);
                        let mut edges = Vec::new();
                        if let Some(target) = right.entry {
                            edges.extend(left.fringe.iter().map(|&source| [source, target]));
                        }
                        let mut result = Fragment::combine([left, right]);
                        result.entry = entry;
                        result.fringe = fringe;
                        result.edges.extend(edges);
                        result.append(Fragment::single(id))
                    } else {
                        left.append(right).append(Fragment::single(id))
                    };
                    fragments.push(flow);
                }
            }
        }
        fragments.pop().unwrap()
    }
    fn block_is_container(&self, parent: NodeId) -> bool {
        let node = &self.graph.nodes[parent as usize];
        node.kind == "METHOD"
            || node.kind == "CONTROL_STRUCTURE"
            || matches!(
                node.name.as_deref(),
                Some("<operator>.conditional" | "<operator>.logicalAnd" | "<operator>.logicalOr")
            )
    }
    fn expression_block(
        &mut self,
        expressions: &[Expr],
        span: &Span,
        parent: NodeId,
        argument: Option<usize>,
    ) -> Fragment {
        let designated = self.graph.nodes[parent as usize].name.as_deref()
            == Some("<operator>.arrayInitializer")
            && expressions.iter().all(
                |expression| matches!(&expression.kind, ExprKind::Binary { op, .. } if op == "="),
            );
        // Designator conversion creates a block without CODE; its generated
        // getter exposes <empty>, while ordinary expression blocks use source.
        let id = self.node("BLOCK", span, None, designated.then_some("<empty>"));
        self.ast(parent, id, argument);
        let mut flow = Fragment::default();
        for expression in expressions {
            flow = flow.append(self.expression(expression, id, None));
        }
        if !self.block_is_container(parent) {
            flow = flow.append(Fragment::single(id));
        }
        flow
    }
    fn cast_type_code(&self, span: &Span) -> Option<&str> {
        let code = self.code(span);
        let (open, close, offset) = if code.starts_with('(') {
            ('(', ')', 0)
        } else if [
            "static_cast",
            "dynamic_cast",
            "reinterpret_cast",
            "const_cast",
        ]
        .iter()
        .any(|name| code.starts_with(name))
        {
            ('<', '>', code.find('<')?)
        } else {
            return None;
        };
        let mut depth = 0;
        for (position, ch) in code[offset..].char_indices() {
            if ch == open {
                depth += 1;
            }
            if ch == close {
                depth -= 1;
                if depth == 0 {
                    let mut type_code = code[offset + 1..offset + position].trim();
                    while let Some(rest) = type_code.strip_prefix("__extension__")
                        && rest.starts_with(char::is_whitespace)
                    {
                        type_code = rest.trim_start();
                    }
                    return Some(type_code);
                }
            }
        }
        None
    }
    fn closure_for_expression<'a>(&'a self, expression: &'a Expr) -> Option<&'a Closure> {
        match &expression.kind {
            ExprKind::Lambda(closure) => Some(closure),
            ExprKind::Identifier(name) => self
                .binding(name)
                .and_then(|(id, _)| self.closures.get(id))
                .or_else(|| self.inherited_closures.get(name)),
            ExprKind::Bracketed(inner)
            | ExprKind::Generated {
                expression: inner, ..
            } => self.closure_for_expression(inner),
            ExprKind::Unary { op, argument, .. } if matches!(op.as_str(), "*" | "&") => {
                self.closure_for_expression(argument)
            }
            _ => None,
        }
    }
    fn pointer_call_expression(&self, expression: &Expr) -> bool {
        match &expression.kind {
            ExprKind::Identifier(name) => self
                .binding(name)
                .is_some_and(|(id, ty)| ty.contains('*') || self.function_pointers.contains(id)),
            ExprKind::Bracketed(inner)
            | ExprKind::Generated {
                expression: inner, ..
            } => self.pointer_call_expression(inner),
            _ => self
                .expression_type(expression)
                .is_some_and(|ty| ty.contains('*')),
        }
    }
    fn member_binding_is_opaque(&self, callee: &Expr) -> bool {
        let ExprKind::Member { base, name, .. } = &callee.kind else {
            return false;
        };
        if name.contains("::") {
            return true;
        }
        self.receiver_has_known_type(base)
    }
    fn receiver_has_known_type(&self, base: &Expr) -> bool {
        // A known owner can require inheritance, overload or qualified lookup
        // that we have not implemented. Retain the prior base-only AST rather
        // than treating our incomplete lookup as CDT's problem binding.
        let owner = match &base.kind {
            ExprKind::Call { callee, arguments } => self
                .resolve_call(callee, arguments)
                .map(|method| method.binding_return_type.clone()),
            _ => self.expression_type(base),
        };
        if owner.is_some_and(|ty| {
            let owner = ty
                .trim_end_matches(['*', '&'])
                .split_whitespace()
                .filter(|word| !matches!(*word, "const" | "volatile"))
                .collect::<Vec<_>>()
                .join(" ");
            self.known_types.contains(&owner)
        }) {
            return true;
        }
        // This is a refusal boundary, not result-type inference: a known
        // carrier through indexing/field access can require missing lookup.
        // Do not turn that missing evidence into a guessed problem binding.
        match &base.kind {
            ExprKind::Index { base, .. } | ExprKind::Member { base, .. } => {
                self.receiver_has_known_type(base)
            }
            ExprKind::Bracketed(inner)
            | ExprKind::Generated {
                expression: inner, ..
            }
            | ExprKind::Unary {
                argument: inner, ..
            } => self.receiver_has_known_type(inner),
            _ => false,
        }
    }
    fn specialization_for_lookup(&self, key: &str) -> Option<usize> {
        key.rsplit_once('.')
            .filter(|(owner, _)| *owner == self.method_scope)
            .and(self.class_specialization)
    }
    fn resolve_call(&self, callee: &Expr, arguments: &[Expr]) -> Option<&Function> {
        let mut keys = Vec::new();
        match &callee.kind {
            ExprKind::Identifier(name) => {
                if self.cpp && !name.contains("::") && !self.method_scope.is_empty() {
                    keys.push(format!("{}.{}", self.method_scope, name));
                }
                keys.push(name.trim_start_matches("::").replace("::", "."));
            }
            ExprKind::Member { base, name, .. } if self.cpp => {
                if name.contains("::") {
                    // A base/namespace qualifier requires C++ qualified lookup,
                    // not a same-named method on the receiver's type or a
                    // guessed global owner. Retain the callee text unresolved.
                    return None;
                } else {
                    let owner = self.expression_type(base)?;
                    let owner = owner.trim_end_matches(['*', '&']).replace("::", ".");
                    keys.push(format!("{owner}.{name}"));
                }
            }
            _ => return None,
        }
        for key in keys {
            let Some(methods) = self.methods.get(&key) else {
                continue;
            };
            let specialization = self.specialization_for_lookup(&key);
            let mut identities = HashSet::new();
            let candidates: Vec<_> = methods
                .iter()
                .copied()
                .filter(|method| method.class_specialization == specialization)
                .filter(|method| {
                    let variadic = method.parameters.last().is_some_and(|p| {
                        p.type_name == "..." || self.code(&p.span).trim() == "..."
                    });
                    let void_only = method.parameters.len() == 1
                        && method.parameters[0].name.is_empty()
                        && method.parameters[0].type_name == "void";
                    let arity = method.parameters.len() - usize::from(variadic || void_only);
                    (arguments.len() == arity || variadic && arguments.len() >= arity)
                        && identities.insert(method.full_name.as_str())
                })
                .collect();
            if candidates.len() == 1 {
                return Some(candidates[0]);
            }
            let mut typed = candidates.into_iter().filter(|method| {
                method
                    .parameters
                    .iter()
                    .zip(arguments)
                    .all(|(parameter, argument)| {
                        self.expression_type(argument)
                            .is_some_and(|ty| ty == parameter.type_name)
                    })
            });
            if let Some(method) = typed.next()
                && typed.next().is_none()
            {
                return Some(method);
            }
        }
        None
    }
    fn expression_type(&self, expression: &Expr) -> Option<String> {
        match &expression.kind {
            ExprKind::Identifier(name) => self.binding(name).map(|(_, ty)| ty.clone()),
            ExprKind::Literal(value) if value.starts_with('"') => Some("char*".into()),
            ExprKind::Literal(value) if value.starts_with('\'') => Some("char".into()),
            ExprKind::Literal(value) if value.chars().all(|c| c.is_ascii_digit()) => {
                Some("int".into())
            }
            ExprKind::Literal(value) if matches!(value.as_str(), "true" | "false") => {
                Some("bool".into())
            }
            ExprKind::Cast { type_name, .. } => Some(type_name.clone()),
            ExprKind::Bracketed(inner)
            | ExprKind::Generated {
                expression: inner, ..
            } => self.expression_type(inner),
            ExprKind::Unary { op, argument, .. } if op == "*" => self
                .expression_type(argument)
                .and_then(|ty| ty.strip_suffix('*').map(str::to_string)),
            ExprKind::Unary { op, argument, .. } if op == "&" => {
                self.expression_type(argument).map(|ty| format!("{ty}*"))
            }
            _ => None,
        }
    }
    fn qualified_owner(
        &mut self,
        names: &[&str],
        span: &Span,
        parent: NodeId,
        argument: Option<usize>,
    ) -> Fragment {
        let Some((&head, tail)) = names.split_first() else {
            return Fragment::default();
        };
        if tail.is_empty() {
            return Fragment::single(self.identifier_node(head, span, parent, argument, false));
        }
        let id = self.node(
            "CALL",
            span,
            Some("<operator>.fieldAccess"),
            Some(&names.join("::")),
        );
        self.ast(parent, id, argument);
        Fragment::single(self.identifier_node(head, span, id, Some(1), false))
            .append(self.qualified_owner(tail, span, id, Some(2)))
            .append(Fragment::single(id))
    }
    #[allow(clippy::too_many_arguments)] // Syntax and AST placement are independent macro inputs.
    fn macro_call(
        &mut self,
        expression: &Expr,
        parent: NodeId,
        argument: Option<usize>,
    ) -> Fragment {
        let ExprKind::MacroCall {
            name,
            arguments,
            expansion,
            arity,
        } = &expression.kind
        else {
            unreachable!()
        };
        let span = &expression.span;
        let id = self.node("CALL", span, Some(name), None);
        self.graph.nodes[id as usize].method_full_name = Some(format!(":-1:-1:{name}:{arity}"));
        self.ast(parent, id, argument);
        let mut invocation = Fragment::default();
        for (position, argument) in arguments.iter().enumerate() {
            invocation = invocation.append(self.expression(argument, id, Some(position + 1)));
        }
        invocation = invocation.append(Fragment::single(id));
        let block = self.node("BLOCK", span, None, Some(""));
        self.graph.nodes[block as usize].type_name = Some("ANY".into());
        self.ast(id, block, None);
        let expansion = self.expression(expansion, block, Some(1));
        // INLINED calls preserve a bypass and an expanded-code path. Their
        // final AST child is an expansion block, excluded as a raw CFG vertex.
        let entry = invocation.entry;
        let mut fringe = invocation.fringe.clone();
        fringe.extend(&expansion.fringe);
        let target = expansion.entry;
        let mut flow = Fragment::combine([invocation, expansion]);
        if let Some(target) = target {
            flow.edges.push([id, target]);
        }
        flow.entry = entry;
        flow.fringe = fringe;
        flow
    }
    fn condition(&mut self, expression: &Expr, parent: NodeId, _wrap: bool) -> Fragment {
        let before = self.graph.nodes.len();
        let flow = self.condition_expression(expression, parent);
        if self.graph.nodes.len() > before {
            self.edge(parent, before as NodeId, "CONDITION", None);
        }
        flow
    }
    fn condition_expression(&mut self, expression: &Expr, parent: NodeId) -> Fragment {
        let before = self.graph.nodes.len();
        if let ExprKind::List(expressions) = &expression.kind {
            let flow = self.expression_block(expressions, &expression.span, parent, None);
            self.graph.nodes[before].code.clear();
            flow
        } else {
            self.expression(expression, parent, None)
        }
    }
    /// Decompilers spell an infinite loop `while (1)`, `while (true)` or, in
    /// IDA, `while ( 2 )`, whereas source mostly uses `for (;;)`. Joern 4.0.150
    /// omits the CFG condition node and exit edge only for `for (;;)`. Unless
    /// `joern_loop_conditions` is set, a constant-true condition keeps its AST
    /// but lowers like that omitted condition.
    fn unconditional(&self, condition: &Expr) -> bool {
        if self.joern_loop_conditions {
            return false;
        }
        literal_truth(condition) == Some(true)
    }
    /// Joern 4.0.150 selects FOR children by `order`, rather than CONDITION
    /// edges. `slots` holds the initializer and each nonempty condition or
    /// update; empty expression ASTs consume no order. A compound body keeps
    /// explicit order 4, while other bodies shift into the vacant slots.
    fn for_loop(&mut self, id: NodeId, mut slots: Vec<Fragment>, body: &Stmt) -> Fragment {
        let first_body_edge = self.graph.edges.len();
        let parts = self.statement_parts(body, id);
        let locals = self.graph.edges[first_body_edge..]
            .iter()
            .filter(|edge| {
                edge.source == id
                    && edge.kind == "AST"
                    && self.graph.nodes[edge.target as usize].kind == "LOCAL"
            })
            .count();
        if matches!(body.kind, StmtKind::Block(_)) {
            while slots.len() < 3 {
                slots.push(Fragment::default());
            }
        }
        slots.extend(parts);
        let mut slots = slots.into_iter().skip(locals);
        let initial = slots.next().unwrap_or_default();
        let condition = slots.next().unwrap_or_default();
        let update = slots.next().unwrap_or_default();
        let body = slots.next().unwrap_or_default();
        let breaks = body.breaks.clone();
        let continues = body.continues.clone();
        let update_entry = update.entry;
        let inner = body.append(update);
        let loop_entry = condition.entry.or(inner.entry);
        let entry = initial.entry.or(loop_entry);
        let mut fringe = condition.fringe.clone();
        fringe.extend(breaks);
        let mut links = Vec::new();
        if let Some(target) = loop_entry {
            links.extend(
                initial
                    .fringe
                    .iter()
                    .chain(&inner.fringe)
                    .map(|&source| [source, target]),
            );
        }
        if let Some(target) = inner.entry.or(condition.entry) {
            links.extend(condition.fringe.iter().map(|&source| [source, target]));
        }
        if let Some(target) = update_entry.or(loop_entry) {
            links.extend(continues.iter().map(|&source| [source, target]));
        }
        let mut flow = Fragment::combine([initial, condition, inner]);
        flow.entry = entry;
        flow.fringe = fringe;
        // cfgForForStatement lists the loop's own edges before the nested
        // ones, which orders the successors of a node ending the body.
        flow.edges.splice(0..0, links);
        flow.breaks.clear();
        flow.continues.clear();
        flow
    }
    fn branch(&mut self, statement: &Stmt, parent: NodeId) -> Fragment {
        if matches!(statement.kind, StmtKind::Block(_)) {
            return self.statement(statement, parent, false);
        }
        let block = self.node("BLOCK", &statement.span, None, Some(""));
        self.ast(parent, block, None);
        self.scopes.push(HashMap::new());
        let flow = self.statement(statement, block, false);
        self.scopes.pop();
        flow
    }
    fn if_branch(&mut self, statement: &Stmt, parent: NodeId, discarded: bool) -> Fragment {
        let diagnostic_count = self.diagnostics.len();
        let flow = self.branch(statement, parent);
        if discarded {
            // The parsed subtree remains in the CPG. Its unresolved executable
            // effects and labels cannot participate in this method's CFG.
            self.diagnostics.truncate(diagnostic_count);
            Fragment::default()
        } else {
            flow
        }
    }
    fn declarations(
        &mut self,
        declarations: &[Declaration],
        span: &Span,
        parent: NodeId,
    ) -> Fragment {
        self.declaration_parts(declarations, span, parent)
            .into_iter()
            .fold(Fragment::default(), Fragment::append)
    }
    fn declaration_parts(
        &mut self,
        declarations: &[Declaration],
        span: &Span,
        parent: NodeId,
    ) -> Vec<Fragment> {
        let mut parts = Vec::new();
        for declaration in declarations {
            if declaration.problem {
                let unknown = self.node("UNKNOWN", &declaration.span, None, None);
                self.ast(parent, unknown, None);
                parts.push(Fragment::single(unknown));
                continue;
            }
            let code = if declaration.is_typedef {
                self.code(span).to_string()
            } else {
                format!("{} {}", declaration.type_name, declaration.name)
            };
            let local = self.node(
                if declaration.is_typedef {
                    "TYPE_DECL"
                } else {
                    "LOCAL"
                },
                &declaration.span,
                Some(&declaration.name),
                Some(&code),
            );
            if !declaration.is_typedef {
                self.graph.nodes[local as usize].type_name = Some(declaration.type_name.clone());
                self.scopes.last_mut().unwrap().insert(
                    declaration.name.clone(),
                    (local, declaration.type_name.clone()),
                );
            }
            self.ast(parent, local, None);
            parts.push(Fragment::default());
        }
        // CDT emits every local first, then every array allocation, followed
        // by initializers. An initialized VLA still evaluates its bounds.
        for declaration in declarations {
            if !declaration.problem && !declaration.dimensions.is_empty() {
                let assignment = self.node(
                    "CALL",
                    &declaration.span,
                    Some("<operator>.assignment"),
                    None,
                );
                self.graph.nodes[assignment as usize].type_name =
                    Some(declaration.type_name.clone());
                self.ast(parent, assignment, None);
                let lhs = self.declaration_identifier(declaration, assignment, 1);
                let allocation =
                    self.node("CALL", &declaration.span, Some("<operator>.alloc"), None);
                self.graph.nodes[allocation as usize].type_name =
                    Some(declaration.type_name.clone());
                self.ast(assignment, allocation, Some(2));
                let mut bounds = Fragment::single(lhs);
                for (index, expression) in declaration.dimensions.iter().enumerate() {
                    bounds =
                        bounds.append(self.expression(expression, allocation, Some(index + 1)));
                }
                parts.push(
                    bounds
                        .append(Fragment::single(allocation))
                        .append(Fragment::single(assignment)),
                );
            }
        }
        for declaration in declarations {
            if declaration.problem {
                continue;
            }
            if let Some(initializer) = &declaration.initializer {
                let closure = self.closure_for_expression(initializer).cloned();
                let code = self.code(&declaration.span).to_string();
                let id = self.node(
                    "CALL",
                    &declaration.span,
                    Some("<operator>.assignment"),
                    Some(&code),
                );
                self.ast(parent, id, None);
                let lhs = self.declaration_identifier(declaration, id, 1);
                let rhs = self.expression(initializer, id, Some(2));
                parts.push(
                    Fragment::single(lhs)
                        .append(rhs)
                        .append(Fragment::single(id)),
                );
                if let Some(closure) = closure
                    && let Some(&(local, _)) = self.binding(&declaration.name)
                {
                    self.closures.insert(local, closure);
                }
            }
        }
        parts
    }
    fn statement_parts(&mut self, statement: &Stmt, parent: NodeId) -> Vec<Fragment> {
        // CDT labels and declarations expand into sibling AST roots. Control
        // flow selects those roots by order rather than by source statement.
        match &statement.kind {
            StmtKind::Sequence(statements) => statements
                .iter()
                .flat_map(|statement| self.statement_parts(statement, parent))
                .collect(),
            // A C `ns::f(x);` statement: no node, see `bare_label_problem`.
            StmtKind::Label {
                statement: following,
                ..
            } if matches!(following.kind, StmtKind::Problem) => Vec::new(),
            StmtKind::Label {
                name,
                statement: following,
            } => {
                let id = self.node("JUMP_TARGET", &statement.span, Some(name), Some(name));
                self.ast(parent, id, None);
                let mut label = Fragment::single(id);
                label.labels.insert(name.clone(), id);
                let mut parts = vec![label];
                parts.extend(self.statement_parts(following, parent));
                parts
            }
            StmtKind::Case(expression) => {
                let name = expression
                    .as_ref()
                    .map(|value| format!("case {}", self.code(&value.span)))
                    .unwrap_or_else(|| "default".into());
                let id = self.node("JUMP_TARGET", &statement.span, Some(&name), Some(&name));
                self.ast(parent, id, None);
                let mut label = Fragment::single(id);
                label.cases.push((id, expression.is_none()));
                let mut parts = vec![label];
                if let Some(expression) = expression {
                    parts.push(self.condition_expression(expression, parent));
                }
                parts
            }
            StmtKind::Declaration(declarations) => {
                self.declaration_parts(declarations, &statement.span, parent)
            }
            StmtKind::Empty | StmtKind::Problem => Vec::new(),
            _ => vec![self.statement(statement, parent, false)],
        }
    }
    fn statement(&mut self, statement: &Stmt, parent: NodeId, _try_return: bool) -> Fragment {
        match &statement.kind {
            StmtKind::Sequence(statements) => {
                let mut flow = Fragment::default();
                for statement in statements {
                    flow = flow.append(self.statement(statement, parent, false));
                }
                flow
            }
            StmtKind::Block(statements) => {
                let code = self.code(&statement.span);
                let empty = code == "{}" || code.is_empty();
                let id = self.node("BLOCK", &statement.span, None, empty.then_some(""));
                self.ast(parent, id, None);
                self.scopes.push(HashMap::new());
                let mut flow = Fragment::default();
                for statement in statements {
                    flow = flow.append(self.statement(statement, id, false));
                }
                self.scopes.pop();
                if !self.block_is_container(parent) {
                    flow = flow.append(Fragment::single(id));
                }
                flow
            }
            StmtKind::Expression(expression) => {
                let flow = self.expression(expression, parent, None);
                // The parser represents block-scope C++ static_assert as a
                // call. Its operands belong in the AST, but none run at runtime.
                if self.cpp
                    && !self.joern_cpp_control_flow
                    && matches!(&expression.kind, ExprKind::Call { callee, .. }
                        if matches!(&callee.kind, ExprKind::Identifier(name) if name == "static_assert"))
                {
                    Fragment::default()
                } else {
                    flow
                }
            }
            StmtKind::Declaration(declarations) => {
                self.declarations(declarations, &statement.span, parent)
            }
            StmtKind::FunctionDefinition { name, full_name } => {
                let id = self.node("METHOD", &statement.span, Some(name), None);
                let method = &mut self.graph.nodes[id as usize];
                method.method_full_name = Some(full_name.clone());
                method.external_ref = Some(ExternalReference {
                    method_full_name: full_name.clone(),
                    node: 0,
                });
                self.ast(parent, id, None);
                // Joern retains the nested method in the enclosing AST, but
                // converts its body only in the separate method CFG.
                Fragment::default()
            }
            StmtKind::Empty | StmtKind::Problem => Fragment::default(),
            StmtKind::Return(expression) => {
                let id = self.node("RETURN", &statement.span, None, None);
                self.ast(parent, id, None);
                let flow = expression
                    .as_ref()
                    .map(|expression| self.expression(expression, id, Some(1)))
                    .unwrap_or_default();
                let fringe = if self.try_depth != 0 {
                    flow.fringe.clone()
                } else {
                    Vec::new()
                };
                flow.append(Fragment {
                    entry: Some(id),
                    edges: vec![[id, 1]],
                    fringe,
                    ..Fragment::default()
                })
            }
            StmtKind::Break | StmtKind::Continue => {
                let is_break = matches!(statement.kind, StmtKind::Break);
                let id = self.control(
                    statement,
                    parent,
                    if is_break { "BREAK" } else { "CONTINUE" },
                );
                let mut flow = Fragment {
                    entry: Some(id),
                    ..Fragment::default()
                };
                if is_break {
                    flow.breaks.push(id);
                } else {
                    flow.continues.push(id);
                }
                flow
            }
            StmtKind::Goto(target) => {
                let id = self.control(statement, parent, "GOTO");
                Fragment {
                    entry: Some(id),
                    jumps: vec![(id, target.clone())],
                    ..Fragment::default()
                }
            }
            StmtKind::Label { .. } | StmtKind::Case(_) => self
                .statement_parts(statement, parent)
                .into_iter()
                .fold(Fragment::default(), Fragment::append),
            StmtKind::If {
                is_constexpr,
                condition,
                consequence,
                alternative,
            } => {
                let selected = if *is_constexpr && !self.joern_cpp_control_flow {
                    let selected = literal_truth(condition);
                    if selected.is_none() {
                        self.unsupported(
                            &condition.span,
                            "if constexpr condition requires compile-time evaluation",
                        );
                    }
                    selected
                } else {
                    None
                };
                let id = self.control(statement, parent, "IF");
                self.scopes.push(HashMap::new());
                let condition = self.condition(condition, id, true);
                let yes = self.if_branch(consequence, id, selected == Some(false));
                let no = alternative
                    .as_ref()
                    .map(|alternative| {
                        let else_id = self.node(
                            "CONTROL_STRUCTURE",
                            &alternative.span,
                            Some("ELSE"),
                            Some("else"),
                        );
                        self.ast(id, else_id, None);
                        self.if_branch(alternative, else_id, selected == Some(true))
                    })
                    .unwrap_or_default();
                if let Some(take_yes) = selected {
                    self.scopes.pop();
                    return if take_yes { yes } else { no };
                }
                let entry = condition.entry;
                let mut fringe = if yes.entry.is_some() {
                    yes.fringe.clone()
                } else {
                    condition.fringe.clone()
                };
                fringe.extend(if no.entry.is_some() {
                    &no.fringe
                } else {
                    &condition.fringe
                });
                let mut links = Vec::new();
                for target in [yes.entry, no.entry].into_iter().flatten() {
                    links.extend(condition.fringe.iter().map(|&source| [source, target]));
                }
                let mut flow = Fragment::combine([condition, yes, no]);
                flow.entry = entry;
                flow.fringe = fringe;
                flow.edges.extend(links);
                self.scopes.pop();
                flow
            }
            StmtKind::ConstevalIf(Some(body)) => self.statement(body, parent, false),
            StmtKind::ConstevalIf(None) => Fragment::default(),
            // c2cpg 4.0.150 converts a while or switch whose condition is a
            // declaration to no CFG at all, body included.
            StmtKind::While { condition, .. } | StmtKind::Switch { condition, .. }
                if self.joern_cpp_control_flow
                    && matches!(condition.kind, ExprKind::Statement(_)) =>
            {
                Fragment::default()
            }
            StmtKind::While { condition, body } => {
                let id = self.control(statement, parent, "WHILE");
                self.scopes.push(HashMap::new());
                let unconditional = self.unconditional(condition);
                let condition = self.condition(condition, id, true);
                if unconditional {
                    // Lower the body through the same order slots as `for (;;)`.
                    let flow = self.for_loop(id, vec![Fragment::default()], body);
                    self.scopes.pop();
                    return flow;
                }
                let label_body = bare_label_problem(body);
                let mut parts = self.statement_parts(body, id).into_iter();
                let body = parts.next().unwrap_or_default();
                let alternative = parts.next().unwrap_or_default();
                let entry = condition.entry;
                let mut fringe = condition.fringe.clone();
                fringe.extend(&body.breaks);
                fringe.extend(&alternative.fringe);
                let mut links = Vec::new();
                if let Some(target) = entry
                    && label_body
                    && body.entry.is_none()
                    && alternative.entry.is_none()
                {
                    // c2cpg's CFG for a label is not empty, so the condition
                    // loops on itself; an empty `{}` or a problem does not.
                    links.extend(condition.fringe.iter().map(|&source| [source, target]));
                }
                if let Some(target) = body.entry {
                    links.extend(condition.fringe.iter().map(|&source| [source, target]));
                }
                if let Some(target) = alternative.entry {
                    links.extend(body.fringe.iter().map(|&source| [source, target]));
                }
                if let Some(target) = entry {
                    links.extend(
                        body.fringe
                            .iter()
                            .chain(&body.continues)
                            .map(|&source| [source, target]),
                    );
                }
                let mut flow = Fragment::combine([condition, body, alternative]);
                flow.entry = entry;
                flow.fringe = fringe;
                // cfgForWhileStatement: own edges precede the nested ones.
                flow.edges.splice(0..0, links);
                flow.breaks.clear();
                flow.continues.clear();
                self.scopes.pop();
                flow
            }
            StmtKind::DoWhile { body, condition } => {
                let id = self.control(statement, parent, "DO");
                let body = self
                    .statement_parts(body, id)
                    .into_iter()
                    .next()
                    .unwrap_or_default();
                let condition = self.condition(condition, id, true);
                let entry = body.entry.or(condition.entry);
                let mut fringe = condition.fringe.clone();
                fringe.extend(&body.breaks);
                let mut links = Vec::new();
                if let Some(target) = condition.entry {
                    links.extend(
                        body.fringe
                            .iter()
                            .chain(&body.continues)
                            .map(|&source| [source, target]),
                    );
                }
                if let Some(target) = entry {
                    links.extend(condition.fringe.iter().map(|&source| [source, target]));
                }
                let mut flow = Fragment::combine([body, condition]);
                flow.entry = entry;
                flow.fringe = fringe;
                // cfgForDoStatement: own edges precede the nested ones.
                flow.edges.splice(0..0, links);
                flow.breaks.clear();
                flow.continues.clear();
                flow
            }
            StmtKind::For {
                initializer,
                condition,
                update,
                body,
            } => {
                let id = self.control(statement, parent, "FOR");
                self.scopes.push(HashMap::new());
                let initial_block = self.node("BLOCK", &statement.span, None, Some(""));
                self.ast(id, initial_block, None);
                let initial = initializer
                    .as_ref()
                    .map(|initial| self.statement(initial, initial_block, false))
                    .unwrap_or_default();
                // c2cpg converts the initializer in its own block scope and
                // pops it before visiting the condition, update and body.
                let names = self.scopes.pop().unwrap_or_default().into_keys().collect();
                self.for_initializer_names.push(names);
                self.scopes.push(HashMap::new());
                let mut slots = vec![initial];
                if let Some(condition) = condition {
                    let before = self.graph.nodes.len();
                    let flow = self.condition(condition, id, true);
                    if self.graph.nodes.len() != before && !self.unconditional(condition) {
                        slots.push(flow);
                    }
                }
                if let Some(update) = update {
                    let before = self.graph.nodes.len();
                    let flow = self.expression(update, id, None);
                    if self.graph.nodes.len() != before {
                        slots.push(flow);
                    }
                }
                let flow = self.for_loop(id, slots, body);
                self.scopes.pop();
                self.for_initializer_names.pop();
                flow
            }
            // CDT cannot parse a C++20 init-statement, so Joern has no loop.
            StmtKind::RangeFor {
                initializer: Some(_),
                ..
            } if self.joern_cpp_control_flow => Fragment::default(),
            StmtKind::RangeFor {
                initializer,
                declaration,
                iterable,
                body,
            } => {
                let id = self.control(statement, parent, "FOR");
                self.scopes.push(HashMap::new());
                let initial = initializer
                    .as_ref()
                    .map(|statement| self.statement(statement, id, false))
                    .unwrap_or_default();
                let initial = initial.append(self.expression(iterable, id, None));
                self.declarations(
                    &[Declaration {
                        initializer: None,
                        dimensions: Vec::new(),
                        ..declaration.clone()
                    }],
                    &declaration.span,
                    id,
                );
                if self.joern_cpp_control_flow {
                    // Joern 4.0.150 selects for children by local count and order.
                    // Its range-for body occupies the condition slot, while the
                    // initializer is never evaluated.
                    let mut condition = self.statement(body, id, false);
                    if let Some(target) = condition.entry {
                        condition
                            .edges
                            .extend(condition.fringe.iter().map(|&source| [source, target]));
                    }
                    condition.breaks.clear();
                    condition.continues.clear();
                    self.scopes.pop();
                    return condition;
                }
                // The iterator protocol is implicit. Represent its test and
                // advance without inventing calls to particular overloads.
                let test = self.node("UNKNOWN", &iterable.span, None, Some("<range-for test>"));
                self.ast(id, test, None);
                let mut body = self.statement(body, id, false);
                let mut fringe = vec![test];
                fringe.append(&mut body.breaks);
                let mut links = Vec::new();
                if let Some(body_entry) = body.entry {
                    links.push([test, body_entry]);
                }
                if body.entry.is_none() || !body.fringe.is_empty() || !body.continues.is_empty() {
                    let advance =
                        self.node("UNKNOWN", &iterable.span, None, Some("<range-for advance>"));
                    self.ast(id, advance, None);
                    links.push([advance, test]);
                    if body.entry.is_none() {
                        links.push([test, advance]);
                    }
                    links.extend(
                        body.fringe
                            .iter()
                            .chain(&body.continues)
                            .map(|&node| [node, advance]),
                    );
                }
                body.continues.clear();
                let initial = initial.append(Fragment::single(test));
                let entry = initial.entry;
                let mut flow = Fragment::combine([initial, body]);
                flow.entry = entry;
                flow.fringe = fringe;
                flow.edges.extend(links);
                self.scopes.pop();
                flow
            }
            StmtKind::Switch { condition, body } => {
                let id = self.control(statement, parent, "SWITCH");
                let condition = self.condition(condition, id, false);
                let body = self
                    .statement_parts(body, id)
                    .into_iter()
                    .next()
                    .unwrap_or_default();
                let entry = condition.entry;
                let mut fringe = if body.cases.iter().any(|(_, default)| *default) {
                    Vec::new()
                } else {
                    condition.fringe.clone()
                };
                fringe.extend(&body.breaks);
                fringe.extend(&body.fringe);
                let links: Vec<_> = condition
                    .fringe
                    .iter()
                    .flat_map(|&source| body.cases.iter().map(move |&(target, _)| [source, target]))
                    .collect();
                let mut flow = Fragment::combine([condition, body]);
                flow.entry = entry;
                flow.fringe = fringe;
                flow.edges.extend(links);
                flow.cases.clear();
                flow.breaks.clear();
                flow
            }
            StmtKind::Try { body, catches } => {
                let id = self.control(statement, parent, "TRY");
                self.try_depth += 1;
                let body_root = self.graph.nodes.len() as NodeId;
                let try_flow = self.statement(body, id, false);
                let body_has_children = self
                    .graph
                    .edges
                    .iter()
                    .any(|edge| edge.kind == "AST" && edge.source == body_root);
                let mut parts = Vec::new();
                let mut links = Vec::new();
                let mut fringe = try_flow.fringe.clone();
                let entry = try_flow.entry;
                for catch in catches {
                    let catch_id = self.control(&catch.body, id, "CATCH");
                    self.scopes.push(HashMap::new());
                    if let Some(parameter) = &catch.parameter {
                        // Catch binding is lexical. The compatibility CFG
                        // still does not model exception dispatch.
                        let code = format!("{} {}", parameter.type_name, parameter.name);
                        let local =
                            self.node("LOCAL", &parameter.span, Some(&parameter.name), Some(&code));
                        self.graph.nodes[local as usize].type_name =
                            Some(parameter.type_name.clone());
                        self.ast(catch_id, local, None);
                        self.scopes
                            .last_mut()
                            .unwrap()
                            .insert(parameter.name.clone(), (local, parameter.type_name.clone()));
                    }
                    let catch_flow = self.statement(&catch.body, catch_id, false);
                    self.scopes.pop();
                    if let Some(target) = catch_flow.entry {
                        links.extend(try_flow.fringe.iter().map(|&source| [source, target]));
                    }
                    fringe.extend(&catch_flow.fringe);
                    parts.push(catch_flow);
                }
                self.try_depth -= 1;
                parts.insert(0, try_flow);
                if !body_has_children {
                    return Fragment::default();
                }
                let mut flow = Fragment::combine(parts);
                flow.entry = entry;
                flow.fringe = fringe;
                flow.edges.extend(links);
                flow
            }
            StmtKind::Throw(expression) => {
                let id = self.control(statement, parent, "THROW");
                let flow = expression
                    .as_ref()
                    .map(|expression| self.expression(expression, id, Some(1)))
                    .unwrap_or_default();
                flow.append(Fragment {
                    entry: Some(id),
                    edges: vec![[id, 1]],
                    ..Fragment::default()
                })
            }
            StmtKind::Unknown(expressions) => {
                self.unsupported(
                    &statement.span,
                    "unsupported statement; CFG parity is unverified",
                );
                let id = self.node("UNKNOWN", &statement.span, None, None);
                self.ast(parent, id, None);
                let mut flow = Fragment::default();
                for expression in expressions {
                    flow = flow.append(self.expression(expression, id, None));
                }
                flow.append(Fragment::single(id))
            }
        }
    }
}

/// The parser has already accepted the expression name. Scope separators in
/// template arguments do not qualify the callee itself, and punctuation in an
/// operator-function-id is not the start of a template argument list.
fn cpp_call_leaf(name: &str) -> &str {
    let mut leaf = 0;
    let mut depth = 0usize;
    for (index, ch) in name.char_indices() {
        if depth == 0 && index >= leaf {
            let rest = &name[index..];
            if name[leaf..index].trim().is_empty()
                && rest.strip_prefix("operator").is_some_and(|suffix| {
                    !suffix.starts_with(|c: char| c.is_alphanumeric() || c == '_')
                })
            {
                return rest;
            }
            if rest.starts_with("::") {
                leaf = index + 2;
            }
        }
        match ch {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    name[leaf..].trim_start()
}

/// AstNodeBuilder.shortenCode: commons-lang `abbreviate(code, 1000)`, which
/// keeps 997 UTF-16 units of a longer CODE and appends an ellipsis.
fn shorten_code(code: &str) -> Cow<'_, str> {
    const MAX: usize = 1000;
    if code.len() <= MAX {
        return Cow::Borrowed(code);
    }
    let (mut units, mut cut) = (0, code.len());
    for (at, character) in code.char_indices() {
        units += character.len_utf16();
        if units > MAX - 3 && cut == code.len() {
            cut = at;
        }
    }
    if units <= MAX {
        Cow::Borrowed(code)
    } else {
        Cow::Owned(format!("{}...", &code[..cut]))
    }
}

fn is_expression_list(expression: &Expr) -> bool {
    match &expression.kind {
        ExprKind::Generated { expression, .. } => is_expression_list(expression),
        ExprKind::List(_) => true,
        _ => false,
    }
}

fn function_pointer_parameter(fullname: &str, argument: usize) -> Option<String> {
    let (_, signature) = fullname.rsplit_once(':')?;
    let signature = signature.strip_suffix(')')?;
    let parameters = &signature[signature.find('(')? + 1..];
    let mut depth = 0;
    let mut start = 0;
    let mut index = 1;
    for (end, ch) in parameters
        .char_indices()
        .chain(std::iter::once((parameters.len(), ',')))
    {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                if index == argument {
                    let parameter = parameters[start..end].trim();
                    for pointer in ["(*)", "(&)", "(&&)"] {
                        if let Some(position) = parameter.find(pointer) {
                            return Some(format!(
                                "{}{}",
                                &parameter[..position],
                                &parameter[position + pointer.len()..]
                            ));
                        }
                    }
                    return None;
                }
                start = end + 1;
                index += 1;
            }
            _ => (),
        }
    }
    None
}

// Allocation expressions are Unary nodes in our syntax tree, while CDT has
// separate new/delete AST classes. Keep that lexical bridge separate from the
// mechanically translated IASTUnaryExpression operator match.
fn unary_operator(operator: &str, postfix: bool) -> &'static str {
    match operator {
        "sizeof..." => "<operator>.sizeOf",
        "new" => "<operator>.new",
        "delete" | "delete[]" => "<operator>.delete",
        _ => crate::joern_operators::unary_operator(operator, postfix),
    }
}

fn type_id_operand(expression: &Expr) -> bool {
    match &expression.kind {
        ExprKind::TypeSpecifier { .. } => true,
        ExprKind::Generated { expression, .. } => type_id_operand(expression),
        _ => false,
    }
}

fn member_pointer_expression(expression: &Expr) -> bool {
    match &expression.kind {
        ExprKind::Binary { op, .. } => matches!(op.as_str(), ".*" | "->*"),
        ExprKind::Bracketed(inner)
        | ExprKind::Generated {
            expression: inner, ..
        } => member_pointer_expression(inner),
        _ => false,
    }
}

/// Whether a statement is, or a compound statement holds, a C label whose
/// statement CDT could not parse, as in `ns::f(x);`.
fn bare_label_problem(statement: &Stmt) -> bool {
    match &statement.kind {
        StmtKind::Label { statement, .. } => matches!(statement.kind, StmtKind::Problem),
        StmtKind::Block(statements) | StmtKind::Sequence(statements) => {
            statements.iter().any(bare_label_problem)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::cpp_call_leaf;
    use crate::{analyze, graph::Options};
    use serde_json::Value;
    use std::collections::HashMap;

    #[test]
    fn cpp_call_leaves_ignore_template_argument_qualification() {
        for (name, expected) in [
            ("::demo::get<types::Box<int>>", "get<types::Box<int>>"),
            ("demo::operator+<types::Tag>", "operator+<types::Tag>"),
            ("demo::operator< <types::Tag>", "operator< <types::Tag>"),
            ("demo::operator>><types::Tag>", "operator>><types::Tag>"),
            ("demo::myoperator<types::Tag>", "myoperator<types::Tag>"),
            ("demo::operator_names", "operator_names"),
        ] {
            assert_eq!(cpp_call_leaf(name), expected);
        }
    }

    #[test]
    fn gnu_case_range_keeps_joern_ellipsis_operator() {
        let analysis = analyze(
            "int f(int x) { switch (x) { case 1 ... 3: return 1; } return 0; }",
            "input.c",
            &Options::default(),
        )
        .unwrap();
        let cpg = serde_json::to_value(&analysis.functions[0].cpg).unwrap();
        assert!(
            cpg["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|node| node["name"] == "<operator>.op_ellipses"),
            "{cpg}"
        );
    }

    #[test]
    fn nested_function_method_is_an_ast_child_without_parent_cfg_execution() {
        // This definition shape is captured from unchanged Joern in
        // nested_function_declarations.c: the work call belongs to nested.
        let nested_code = "int nested(int x) { return work(x); }";
        let source =
            format!("int work(int);\nint valid_outer(int n) {{ {nested_code} return nested(n); }}");
        let analysis = analyze(
            &source,
            "input.c",
            &Options {
                strict: true,
                preprocessed: true,
                ..Options::default()
            },
        )
        .unwrap();
        assert!(analysis.diagnostics.is_empty());
        let outer = analysis
            .functions
            .iter()
            .find(|function| function.name == "valid_outer")
            .unwrap();
        let nested = analysis
            .functions
            .iter()
            .find(|function| function.name == "nested")
            .unwrap();
        let marker = outer
            .cpg
            .nodes
            .iter()
            .find(|node| node.kind == "METHOD" && node.name.as_deref() == Some("nested"))
            .unwrap();
        assert_eq!(marker.code, nested_code);
        assert_eq!(marker.line, 2);
        assert_eq!(
            marker.method_full_name.as_deref(),
            Some(nested.fullname.as_str())
        );
        let target = marker.external_ref.as_ref().unwrap();
        assert_eq!(target.method_full_name, nested.fullname);
        assert_eq!(target.node, nested.cpg.nodes[0].id);
        assert!(outer.cpg.edges.iter().any(|edge| {
            edge.kind == "AST"
                && edge.target == marker.id
                && outer.cpg.nodes[edge.source as usize].kind == "BLOCK"
        }));
        assert!(!outer.cpg.edges.iter().any(|edge| {
            edge.kind == "CFG" && (edge.source == marker.id || edge.target == marker.id)
        }));
        assert!(
            !outer
                .cpg
                .nodes
                .iter()
                .any(|node| node.kind == "CALL" && node.name.as_deref() == Some("work"))
        );
        assert!(
            nested
                .cpg
                .nodes
                .iter()
                .any(|node| node.kind == "CALL" && node.name.as_deref() == Some("work"))
        );
        assert_eq!(outer.cfg.nodes.len(), 1);
        assert!(outer.cfg.edges.is_empty());
        assert!(!outer.cfg.nodes[0].statements.contains(&marker.id));
    }

    #[test]
    fn deep_binary_expressions_fit_the_default_worker_stack() {
        // Construct and drop the recursive input on a larger caller stack;
        // only lowering runs on the ordinary two-megabyte worker stack.
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                use crate::syntax::{Expr, ExprKind, Span, Stmt, StmtKind};
                const DEPTH: usize = 4096;
                let source = "int deep(int x) { return x; }";
                for right_associated in [false, true] {
                    let mut unit = crate::parser::parse_preprocessed(source, false, true);
                    let identifier = || Expr {
                        kind: ExprKind::Identifier("x".into()),
                        span: Span::default(),
                    };
                    let mut expression = identifier();
                    for index in 0..DEPTH {
                        let (left, right) = if right_associated {
                            (identifier(), expression)
                        } else {
                            (expression, identifier())
                        };
                        expression = Expr {
                            kind: ExprKind::Binary {
                                op: ["+", ",", "&&", "||"][index % 4].into(),
                                left: Box::new(left),
                                right: Box::new(right),
                            },
                            span: Span::default(),
                        };
                    }
                    let StmtKind::Block(body) = &mut unit.functions[0].body.kind else {
                        panic!("missing function body");
                    };
                    body[0] = Stmt {
                        kind: StmtKind::Return(Some(expression)),
                        span: Span::default(),
                    };
                    let function = &unit.functions[0];
                    let known_functions = [function.name.clone()].into_iter().collect();
                    let methods: HashMap<_, _> = [(function.full_name.clone(), vec![function])]
                        .into_iter()
                        .collect();
                    let bindings = super::CallBindings {
                        methods: &methods,
                        known_types: &unit.known_type_names,
                    };
                    let (graph, diagnostics) = std::thread::scope(|scope| {
                        std::thread::Builder::new()
                            .stack_size(2 * 1024 * 1024)
                            .spawn_scoped(scope, || {
                                super::build(
                                    function,
                                    source,
                                    "input.c",
                                    &known_functions,
                                    false,
                                    &bindings,
                                    &Options::default(),
                                )
                            })
                            .unwrap()
                            .join()
                            .unwrap()
                    });
                    assert!(diagnostics.is_empty());
                    assert_eq!(
                        graph
                            .cpg
                            .nodes
                            .iter()
                            .filter(|node| node.kind == "CALL")
                            .count(),
                        DEPTH
                    );
                    assert_eq!(
                        graph
                            .cpg
                            .edges
                            .iter()
                            .filter(|edge| edge.kind == "ARGUMENT")
                            .count(),
                        2 * DEPTH + 1
                    );
                    assert_eq!(
                        graph
                            .cfg
                            .nodes
                            .iter()
                            .map(|node| node.statements.len())
                            .sum::<usize>(),
                        DEPTH + 3
                    );
                    assert_eq!(
                        graph
                            .cfg
                            .nodes
                            .iter()
                            .filter(|node| node.is_entrypoint)
                            .count(),
                        1
                    );
                    assert_eq!(
                        graph
                            .cfg
                            .nodes
                            .iter()
                            .filter(|node| node.is_exitpoint)
                            .count(),
                        1
                    );
                    // A left-associated chain's identifier-only right
                    // operands project away, leaving a single CFG block.
                    if !right_associated {
                        assert_eq!(graph.cfg.nodes.len(), 1);
                        assert!(graph.cfg.edges.is_empty());
                    }
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    fn oracle_node_keys(graph: &crate::graph::FunctionGraph) -> HashMap<u32, String> {
        graph
            .cpg
            .nodes
            .iter()
            .map(|node| {
                let symbol = matches!(
                    node.kind.as_str(),
                    "CALL"
                        | "IDENTIFIER"
                        | "LOCAL"
                        | "METHOD"
                        | "METHOD_PARAMETER_IN"
                        | "METHOD_PARAMETER_OUT"
                )
                .then(|| node.name.as_deref().unwrap_or(""));
                // CONTROL_STRUCTURE formatting is independent of its expression
                // children and does not participate in CFG or dependence edges.
                let code = if node.kind == "CONTROL_STRUCTURE" {
                    ""
                } else {
                    &node.code
                };
                (
                    node.id,
                    serde_json::to_string(&(&node.kind, code, symbol, node.line, node.column))
                        .unwrap(),
                )
            })
            .collect()
    }

    fn assert_frontend_dependence_oracle(source: &str, filename: &str, oracle: &str) {
        use crate::graph::FunctionGraph;
        use std::collections::{BTreeMap, BTreeSet};
        let reference: Value = serde_json::from_str(oracle).unwrap();
        assert_eq!(
            reference["generator"],
            "Original Joern 4.0.150 / dataflowOss and ReachingDefProblem"
        );
        let expected: Vec<FunctionGraph> =
            serde_json::from_value(reference["methods"].clone()).unwrap();
        let actual = analyze(
            source,
            filename,
            &Options {
                strict: true,
                data_flow: true,
                reaching_definitions: true,
                ..Options::default()
            },
        )
        .unwrap();
        assert_eq!(actual.functions.len(), expected.len(), "method coverage");
        for original in expected {
            let native = actual
                .functions
                .iter()
                .find(|function| function.fullname == original.fullname)
                .unwrap_or_else(|| panic!("missing {}", original.fullname));
            assert_eq!(
                native.signature, original.signature,
                "{} signature",
                original.fullname
            );
            assert_eq!(
                native.return_type, original.return_type,
                "{} return type",
                original.fullname
            );
            let old_keys = oracle_node_keys(&original);
            let new_keys = oracle_node_keys(native);
            for keys in [&old_keys, &new_keys] {
                assert_eq!(
                    keys.len(),
                    keys.values().collect::<BTreeSet<_>>().len(),
                    "ambiguous source identities"
                );
            }
            assert_eq!(
                new_keys.values().collect::<BTreeSet<_>>(),
                old_keys.values().collect::<BTreeSet<_>>(),
                "{} nodes",
                original.fullname
            );
            let edge_keys = |function: &FunctionGraph, keys: &HashMap<u32, String>, kind| {
                function
                    .cpg
                    .edges
                    .iter()
                    .filter(|edge| edge.kind == kind)
                    .map(|edge| {
                        let label = if kind == "ARGUMENT"
                            && function.cpg.nodes[edge.source as usize].kind == "RETURN"
                        {
                            ""
                        } else {
                            edge.label.as_deref().unwrap_or("")
                        };
                        (
                            keys[&edge.source].clone(),
                            keys[&edge.target].clone(),
                            label.to_string(),
                        )
                    })
                    .collect::<BTreeSet<_>>()
            };
            for kind in [
                "AST",
                "ARGUMENT",
                "RECEIVER",
                "CFG",
                "REF",
                "PARAMETER_LINK",
                "REACHING_DEF",
            ] {
                assert_eq!(
                    edge_keys(native, &new_keys, kind),
                    edge_keys(&original, &old_keys, kind),
                    "{} {kind}",
                    original.fullname
                );
            }
            let sets = |function: &FunctionGraph, keys: &HashMap<u32, String>| {
                function
                    .reaching_definitions
                    .as_ref()
                    .unwrap()
                    .iter()
                    .map(|definition| {
                        (
                            keys[&definition.node].clone(),
                            (
                                definition
                                    .incoming
                                    .iter()
                                    .map(|node| keys[node].clone())
                                    .collect::<BTreeSet<_>>(),
                                definition
                                    .outgoing
                                    .iter()
                                    .map(|node| keys[node].clone())
                                    .collect::<BTreeSet<_>>(),
                            ),
                        )
                    })
                    .collect::<BTreeMap<_, _>>()
            };
            assert_eq!(
                sets(native, &new_keys),
                sets(&original, &old_keys),
                "{} reaching-definition sets",
                original.fullname
            );
            for old in original.cpg.nodes.iter().filter(|node| {
                node.kind == "METHOD_REF"
                    || node.name.as_deref() == Some("<operator>()")
                    || original.name.starts_with("<lambda>") && node.kind == "IDENTIFIER"
            }) {
                let new = native
                    .cpg
                    .nodes
                    .iter()
                    .find(|node| new_keys[&node.id] == old_keys[&old.id])
                    .unwrap();
                assert_eq!(
                    new.method_full_name, old.method_full_name,
                    "{} method identity",
                    original.fullname
                );
                assert_eq!(new.type_name, old.type_name, "{} type", original.fullname);
            }
        }
    }

    #[test]
    fn cpp_lambda_cfg_receivers_bindings_and_dependence_match_original_joern() {
        assert_frontend_dependence_oracle(
            include_str!("../tests/fixtures/ddg-lambdas/lambdas.cpp"),
            "lambdas.cpp",
            include_str!("../tests/fixtures/ddg-lambdas/joern-4.0.150.json"),
        );
    }

    #[test]
    fn cpp_implicit_fields_and_this_capture_match_original_joern() {
        assert_frontend_dependence_oracle(
            include_str!("../tests/fixtures/ddg-lambdas/fields.cpp"),
            "fields.cpp",
            include_str!("../tests/fixtures/ddg-lambdas/joern-4.0.150-fields.json"),
        );
    }

    #[test]
    fn cpp_member_pointer_receivers_match_original_joern() {
        assert_frontend_dependence_oracle(
            include_str!("../tests/fixtures/ddg-lambdas/method-pointers.cpp"),
            "method-pointers.cpp",
            include_str!("../tests/fixtures/ddg-lambdas/joern-4.0.150-method-pointers.json"),
        );
    }

    #[test]
    fn cpp_namespaced_member_owner_scopes_match_original_joern() {
        assert_frontend_dependence_oracle(
            include_str!("../tests/fixtures/ddg-lambdas/namespaced-fields.cpp"),
            "namespaced-fields.cpp",
            include_str!("../tests/fixtures/ddg-lambdas/joern-4.0.150-namespaced-fields.json"),
        );
    }

    #[test]
    fn cpp_grouped_calls_preserve_typed_pointer_and_unresolved_receivers() {
        assert_frontend_dependence_oracle(
            include_str!("../tests/fixtures/parser-recovery/ambiguous_casts.cpp"),
            "ambiguous_casts.cpp",
            include_str!("../tests/fixtures/ddg-lambdas/joern-4.0.150-grouped-calls.json"),
        );
    }

    #[test]
    fn cpp_bare_constructors_and_qualified_destructors_match_original_joern() {
        assert_frontend_dependence_oracle(
            include_str!("../tests/fixtures/ddg-classes/constructors.cpp"),
            "constructors.cpp",
            include_str!("../tests/fixtures/ddg-classes/joern-4.0.150-constructors-flow.json"),
        );
    }

    #[test]
    fn cpp_namespace_using_resolves_definition_owners() {
        assert_frontend_dependence_oracle(
            include_str!("../tests/fixtures/ddg-classes/using-namespace.cpp"),
            "using-namespace.cpp",
            include_str!("../tests/fixtures/ddg-classes/joern-4.0.150-namespace-flow.json"),
        );
    }

    fn assert_oracle(source: &str, oracle: &str) {
        let reference: Value = serde_json::from_str(oracle).unwrap();
        let filename = if reference["source"]
            .as_str()
            .is_some_and(|name| name.ends_with(".cpp"))
        {
            "input.cpp"
        } else {
            "input.c"
        };
        assert_oracle_with_filename(source, oracle, filename);
    }

    fn assert_oracle_with_filename(source: &str, oracle: &str, filename: &str) {
        let reference: Value = serde_json::from_str(oracle).unwrap();
        let expected = reference["functions"].as_object().unwrap();
        let parsed = analyze(
            source,
            filename,
            &Options {
                strict: true,
                joern_loop_conditions: true,
                ..Options::default()
            },
        )
        .unwrap();
        let visible: Vec<_> = parsed
            .functions
            .iter()
            .filter(|function| !function.cfg.nodes.is_empty())
            .collect();
        assert_eq!(visible.len(), expected.len(), "function coverage");
        for function in visible {
            let cfg = &function.cfg;
            let old = &expected
                .get(&function.name)
                .unwrap_or_else(|| panic!("unexpected {}", function.name))["cfg"];
            let nodes = old["nodes"].as_array().unwrap();
            assert_eq!(cfg.nodes.len(), nodes.len(), "{} nodes", function.name);
            assert_eq!(
                cfg.edges.len(),
                old["edges"].as_array().unwrap().len(),
                "{} edges",
                function.name
            );
            let count = nodes.len();
            let positions: HashMap<_, _> = cfg
                .nodes
                .iter()
                .enumerate()
                .map(|(i, b)| (b.id, i))
                .collect();
            let mut actual = vec![vec![false; count]; count];
            let mut expected = actual.clone();
            for [src, dst] in &cfg.edges {
                actual[positions[src]][positions[dst]] = true;
            }
            for edge in old["edges"].as_array().unwrap() {
                expected[edge[0].as_u64().unwrap() as usize][edge[1].as_u64().unwrap() as usize] =
                    true;
            }
            let actual_roles: Vec<_> = cfg
                .nodes
                .iter()
                .map(|n| (n.is_entrypoint, n.is_exitpoint))
                .collect();
            let expected_roles: Vec<_> = nodes
                .iter()
                .map(|n| {
                    (
                        old["entry"].as_array().unwrap().contains(n),
                        old["exit"].as_array().unwrap().contains(n),
                    )
                })
                .collect();
            assert!(
                isomorphic(
                    &actual,
                    &expected,
                    &actual_roles,
                    &expected_roles,
                    &mut Vec::new(),
                    &mut vec![false; count]
                ),
                "{} topology and roles",
                function.name
            );
            let degenerate = count == 0
                || count == 1
                    && cfg.nodes[0].statements.iter().all(|&id| {
                        function.cpg.nodes[id as usize].cfg_nop.unwrap_or(matches!(
                            function.cpg.nodes[id as usize].kind.as_str(),
                            "METHOD" | "METHOD_RETURN" | "METHOD_REF"
                        ))
                    });
            assert_eq!(
                degenerate,
                old["degenerate"].as_bool().unwrap(),
                "{} degeneracy",
                function.name
            );
        }
    }

    fn isomorphic(
        actual: &[Vec<bool>],
        expected: &[Vec<bool>],
        roles: &[(bool, bool)],
        expected_roles: &[(bool, bool)],
        map: &mut Vec<usize>,
        used: &mut [bool],
    ) -> bool {
        let source = map.len();
        if source == actual.len() {
            return true;
        }
        for target in 0..expected.len() {
            if used[target]
                || roles[source] != expected_roles[target]
                || actual[source][source] != expected[target][target]
                || actual[source].iter().filter(|&&v| v).count()
                    != expected[target].iter().filter(|&&v| v).count()
                || (0..actual.len()).filter(|&i| actual[i][source]).count()
                    != (0..expected.len()).filter(|&i| expected[i][target]).count()
                || map.iter().enumerate().any(|(a, &b)| {
                    actual[source][a] != expected[target][b]
                        || actual[a][source] != expected[b][target]
                })
            {
                continue;
            }
            map.push(target);
            used[target] = true;
            if isomorphic(actual, expected, roles, expected_roles, map, used) {
                return true;
            }
            used[target] = false;
            map.pop();
        }
        false
    }

    #[test]
    fn missing_goto_targets_follow_joerns_unwired_recovery() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/missing_goto_target.c"),
            include_str!("../tests/fixtures/decbench-regressions/missing_goto_target.pyjoern.json"),
        );
    }

    #[test]
    fn terminal_labels_follow_cdt_recovery() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/terminal_label.c"),
            include_str!("../tests/fixtures/decbench-regressions/terminal_label.pyjoern.json"),
        );
    }

    #[test]
    fn inline_assembly_has_a_visible_unknown_node_without_parse_failure() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/gnu_inline_asm.c"),
            include_str!("../tests/fixtures/decbench-regressions/gnu_inline_asm.pyjoern.json"),
        );
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/microsoft_asm_block.c"),
            include_str!("../tests/fixtures/decbench-regressions/microsoft_asm_block.pyjoern.json"),
        );
    }

    #[test]
    fn nested_designators_preserve_joerns_initializer_flow() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/nested_designator.c"),
            include_str!("../tests/fixtures/decbench-regressions/nested_designator.pyjoern.json"),
        );
    }

    #[test]
    fn control_and_expression_graphs_match_original_joern() {
        assert_oracle(
            include_str!("../tests/fixtures/control.c"),
            include_str!("../tests/fixtures/control.pyjoern.json"),
        );
        assert_oracle(
            include_str!("../tests/fixtures/expressions.c"),
            include_str!("../tests/fixtures/expressions.pyjoern.json"),
        );
    }

    #[test]
    fn omitted_for_slots_follow_joerns_ast_child_orders() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/for_slots.c"),
            include_str!("../tests/fixtures/decbench-regressions/for_slots.pyjoern.json"),
        );
    }

    #[test]
    fn constant_true_loop_heads_lower_like_omitted_for_conditions() {
        fn shapes(source: &str, filename: &str, joern_loop_conditions: bool) -> Vec<Vec<String>> {
            let options = Options {
                strict: true,
                joern_loop_conditions,
                ..Options::default()
            };
            let analysis = analyze(source, filename, &options).unwrap();
            assert!(analysis.diagnostics.is_empty(), "{source}");
            let function = &analysis.functions[0];
            let code = |id: u32| {
                let node = &function.cpg.nodes[id as usize];
                if node.kind == "METHOD" {
                    "METHOD".to_string()
                } else {
                    node.code.clone()
                }
            };
            let mut raw: Vec<_> = function
                .cpg
                .edges
                .iter()
                .filter(|edge| edge.kind == "CFG")
                .map(|edge| format!("{} -> {}", code(edge.source), code(edge.target)))
                .collect();
            let blocks: HashMap<_, _> = function
                .cfg
                .nodes
                .iter()
                .map(|block| {
                    let statements: Vec<_> = block.statements.iter().map(|&id| code(id)).collect();
                    let roles = (block.is_entrypoint, block.is_exitpoint);
                    (block.id, format!("{statements:?}{roles:?}"))
                })
                .collect();
            let mut projected: Vec<_> = function
                .cfg
                .edges
                .iter()
                .map(|[source, target]| format!("{} -> {}", blocks[source], blocks[target]))
                .collect();
            raw.sort();
            projected.sort();
            vec![raw, projected]
        }
        let bodies = [
            "{ if (n) break; n++; }",
            "{ if (n) continue; n--; }",
            "n++;",
            "again: n--;",
            ";",
        ];
        for (filename, heads) in [
            (
                "input.c",
                &["while (1)", "while (true)", "while ( 2 )", "for (;0x1u;)"][..],
            ),
            (
                "input.cpp",
                &["while (1)", "while (true)", "for (;true;)"][..],
            ),
        ] {
            for body in bodies {
                let function = |head: &str| format!("int f(int n) {{ {head} {body} return n; }}");
                let expected = shapes(&function("for (;;)"), filename, false);
                for head in heads {
                    let actual = shapes(&function(head), filename, false);
                    assert_eq!(actual, expected, "{filename}: {head} {body}");
                }
                assert_ne!(shapes(&function("while (0)"), filename, false), expected);
            }
        }
        // Joern 4.0.150 keeps the condition literal in the CFG with an exit
        // edge; the default keeps only its AST and CONDITION edge.
        let source = "int f(int n) { while (1) { if (n) break; n++; } return n; }";
        let omitted = "int f(int n) { for (;;) { if (n) break; n++; } return n; }";
        assert_ne!(
            shapes(source, "input.c", true),
            shapes(omitted, "input.c", true)
        );
        let analysis = analyze(source, "input.c", &Options::default()).unwrap();
        let cpg = &analysis.functions[0].cpg;
        let literal = cpg
            .nodes
            .iter()
            .find(|node| node.kind == "LITERAL" && node.code == "1")
            .unwrap();
        assert!(cpg.edges.iter().any(|edge| {
            edge.kind == "CONDITION"
                && edge.target == literal.id
                && cpg.nodes[edge.source as usize].code == "while (1)"
        }));
        assert!(
            !cpg.edges.iter().any(|edge| edge.kind == "CFG"
                && (edge.source == literal.id || edge.target == literal.id))
        );
    }

    #[test]
    fn scalar_labels_follow_joerns_control_child_selection() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/scalar_labels_c.c"),
            include_str!("../tests/fixtures/decbench-regressions/scalar_labels_c.pyjoern.json"),
        );
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/scalar_labels_cpp.cpp"),
            include_str!("../tests/fixtures/decbench-regressions/scalar_labels_cpp.pyjoern.json"),
        );
    }

    #[test]
    fn scalar_for_labels_follow_joerns_sibling_slot_selection() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/scalar_for_labels_c.c"),
            include_str!("../tests/fixtures/decbench-regressions/scalar_for_labels_c.pyjoern.json"),
        );
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/scalar_for_labels_cpp.cpp"),
            include_str!(
                "../tests/fixtures/decbench-regressions/scalar_for_labels_cpp.pyjoern.json"
            ),
        );
    }

    #[test]
    fn typedef_array_bounds_preserve_original_allocations() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/typedef_vla_bounds_c.c"),
            include_str!(
                "../tests/fixtures/decbench-regressions/typedef_vla_bounds_c.pyjoern.json"
            ),
        );
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/typedef_vla_bounds_cpp.cpp"),
            include_str!(
                "../tests/fixtures/decbench-regressions/typedef_vla_bounds_cpp.pyjoern.json"
            ),
        );
    }

    #[test]
    fn condition_lists_and_type_specifiers_match_original_projection() {
        assert_oracle_with_filename(
            include_str!("../tests/fixtures/decbench-regressions/control_projection_c.c"),
            include_str!(
                "../tests/fixtures/decbench-regressions/control_projection_c.pyjoern.json"
            ),
            "input.c",
        );
        assert_oracle_with_filename(
            include_str!("../tests/fixtures/decbench-regressions/control_projection_cpp.cpp"),
            include_str!(
                "../tests/fixtures/decbench-regressions/control_projection_cpp.pyjoern.json"
            ),
            "input.cpp",
        );
    }

    #[test]
    fn multiline_method_refs_follow_original_dot_lifting() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/method_ref_lines.c"),
            include_str!("../tests/fixtures/decbench-regressions/method_ref_lines.pyjoern.json"),
        );
    }

    #[test]
    fn returns_under_nested_try_ancestors_keep_expression_fringe() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/nested_try.cpp"),
            include_str!("../tests/fixtures/decbench-regressions/nested_try.pyjoern.json"),
        );
    }

    #[test]
    fn cpp_qualified_names_follow_joerns_field_access_ast() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/qualified_names.cpp"),
            include_str!("../tests/fixtures/decbench-regressions/qualified_names.pyjoern.json"),
        );
    }

    #[test]
    fn method_references_preserve_unique_and_contextual_bindings() {
        for (source, oracle, filename) in [
            (
                include_str!("../tests/fixtures/decbench-regressions/method_ref_provenance_c.c"),
                include_str!(
                    "../tests/fixtures/decbench-regressions/method_ref_provenance_c.properties.json"
                ),
                "input.c",
            ),
            (
                include_str!(
                    "../tests/fixtures/decbench-regressions/method_ref_provenance_cpp.cpp"
                ),
                include_str!(
                    "../tests/fixtures/decbench-regressions/method_ref_provenance_cpp.properties.json"
                ),
                "input.cpp",
            ),
        ] {
            let reference: Value = serde_json::from_str(oracle).unwrap();
            let expected = reference["data"][0]["method_refs"].as_array().unwrap();
            let analysis = analyze(
                source,
                filename,
                &Options {
                    strict: true,
                    ..Options::default()
                },
            )
            .unwrap();
            assert_eq!(
                analysis
                    .functions
                    .iter()
                    .flat_map(|f| &f.cpg.nodes)
                    .filter(|n| n.kind == "METHOD_REF")
                    .count(),
                expected.len()
            );
            for old in expected {
                let function = analysis
                    .functions
                    .iter()
                    .find(|f| Some(f.fullname.as_str()) == old["owner"].as_str())
                    .unwrap();
                let node = function
                    .cpg
                    .nodes
                    .iter()
                    .find(|n| {
                        n.kind == "METHOD_REF" && Some(n.code.as_str()) == old["code"].as_str()
                    })
                    .unwrap();
                assert_eq!(
                    node.method_full_name.as_deref(),
                    old["method_full_name"].as_str()
                );
                assert_eq!(node.type_name.as_deref(), old["type_name"].as_str());
                let target = old["refs"][0]["fullname"].as_str().unwrap();
                if target == function.fullname {
                    assert!(function.cpg.edges.iter().any(|edge| edge.kind == "REF"
                        && edge.source == node.id
                        && edge.target == 0));
                    assert!(node.external_ref.is_none());
                } else {
                    let external = node.external_ref.as_ref().unwrap();
                    assert_eq!(external.method_full_name, target);
                    assert_eq!(external.node, 0);
                }
            }
        }
    }

    #[test]
    fn grouped_declarators_keep_cdt_scalar_control_children() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/grouped_declarator_control_c.c"),
            include_str!(
                "../tests/fixtures/decbench-regressions/grouped_declarator_control_c.pyjoern.json"
            ),
        );
        assert_oracle(
            include_str!(
                "../tests/fixtures/decbench-regressions/grouped_declarator_control_cpp.cpp"
            ),
            include_str!(
                "../tests/fixtures/decbench-regressions/grouped_declarator_control_cpp.pyjoern.json"
            ),
        );
    }

    #[test]
    fn array_bounds_are_allocated_before_initializers() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/local_arrays_c.c"),
            include_str!("../tests/fixtures/decbench-regressions/local_arrays_c.pyjoern.json"),
        );
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/local_arrays_cpp.cpp"),
            include_str!("../tests/fixtures/decbench-regressions/local_arrays_cpp.pyjoern.json"),
        );
    }

    #[test]
    fn empty_try_body_preserves_original_entry_roles() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/empty_try.cpp"),
            include_str!("../tests/fixtures/decbench-regressions/empty_try.pyjoern.json"),
        );
    }

    #[test]
    fn local_function_pointer_declarations_follow_cdt_recovery() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/local_function_pointer_c.c"),
            include_str!(
                "../tests/fixtures/decbench-regressions/local_function_pointer_c.pyjoern.json"
            ),
        );
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/local_function_pointer_cpp.cpp"),
            include_str!(
                "../tests/fixtures/decbench-regressions/local_function_pointer_cpp.pyjoern.json"
            ),
        );
    }

    #[test]
    fn builtin_macros_preserve_inlined_expansion_paths() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/gnu_builtins_c.c"),
            include_str!("../tests/fixtures/decbench-regressions/gnu_builtins_c.pyjoern.json"),
        );
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/gnu_builtins_cpp.cpp"),
            include_str!("../tests/fixtures/decbench-regressions/gnu_builtins_cpp.pyjoern.json"),
        );
    }

    #[test]
    fn cdt_object_and_function_macros_keep_original_control_flow() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/cdt_builtin_controls_c.c"),
            include_str!(
                "../tests/fixtures/decbench-regressions/cdt_builtin_controls_c.pyjoern.json"
            ),
        );
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/cdt_builtin_controls_cpp.cpp"),
            include_str!(
                "../tests/fixtures/decbench-regressions/cdt_builtin_controls_cpp.pyjoern.json"
            ),
        );
    }

    #[test]
    fn comma_statement_expressions_preserve_visible_joins() {
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/gnu_assertions_c.c"),
            include_str!("../tests/fixtures/decbench-regressions/gnu_assertions_c.pyjoern.json"),
        );
        assert_oracle(
            include_str!("../tests/fixtures/decbench-regressions/gnu_assertions_cpp.cpp"),
            include_str!("../tests/fixtures/decbench-regressions/gnu_assertions_cpp.pyjoern.json"),
        );
    }
}
