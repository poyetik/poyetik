// The policy's rule of inferred type parameters (CLAUDE.md, TypeScript): a type parameter of
// an exported function, or of a public method of an exported class, is inferred from a
// required argument, so that no caller names a type its value does not have. A parameter
// carried only by an optional, defaulted or rest argument, or by none, lets a caller name a
// type and pass nothing of it (`loadPatch<ProtectedOutput>(wasm, patch, 48_000)` would load a
// raw output typed as protected); the remedy is overloads, each naming its parameter only
// where a required argument carries it. typescript-eslint's `no-unnecessary-type-parameters`
// refuses neither form (measured 2026-11-29, #24 step 150), so the policy holds its own.
//
// It reads the functions a file exports by their declaration, by a list of its own or as its
// default, and the public methods of the classes it exports so; a variable by its declared
// function type or call signatures, else by its initializer, a function or an alias of a
// function or variable the file declares. It does not resolve a type or a function by a name
// the file does not declare as one (a variable typed `Loader`, an alias of an import: #24
// step 306). It does not read yet a
// class's own type parameters, which its constructor's arguments carry, its properties
// holding a function, or a class a constant holds (#24 step 208); and it finds a parameter by
// its name, through a nested signature or a mapped type that declares the same name, counts
// it carried in a callback's argument, which no caller's value fixes, and in a part that may
// be empty (an array, a tuple's rest, an index signature: `pick<O>([])`), and does not see a
// part a named type makes optional, `Partial<{ output: O }>` (#24 step 209).
//
// The rule reads the TypeScript compiler's own syntax tree of the file (`ts.createSourceFile`),
// never ESLint's, so that every element of the tree it reads is typed by the compiler that defines
// it.
import type { Rule } from "eslint";
import ts from "typescript";

/** The rule's name in the policy's plugin, `poyetik/inferred-type-parameters`. */
export const INFERRED_RULE = "inferred-type-parameters";

/** What the rule says of `parameter`, a type parameter of `callable` no required argument carries. */
export function inferredMessage(parameter: string, callable: string): string {
  return `Infer \`${parameter}\` of \`${callable}\` from a required argument, or split the signature into overloads that name it only where one carries it, so that no caller names a type its value does not have.`;
}

/** Whether `node` carries `modifier`. */
function has(node: ts.HasModifiers, modifier: ts.SyntaxKind): boolean {
  return ts.getModifiers(node)?.some((each) => each.kind === modifier) ?? false;
}

/** Whether `node` is a reference to the type named `name`, unqualified. */
function referenced(node: ts.Node, name: string): boolean {
  return ts.isTypeReferenceNode(node) && ts.isIdentifier(node.typeName) && node.typeName.text === name;
}

/**
 * Whether `node` is a part of a type a caller's value may leave out, as written: an optional
 * property or method (`output?: O`, `make?(): O`), an optional element of a tuple (`[O?]`,
 * `[output?: O]`) or the values of a mapped type made optional (`{ [K in X]?: O }`, a `-?`
 * making them required). An optional part a named type makes (`Partial<{ output: O }>`) is
 * not written here, so it is not seen (#24 step 209).
 */
function optional(node: ts.Node): boolean {
  return (
    ((ts.isPropertySignature(node) || ts.isMethodSignature(node) || ts.isNamedTupleMember(node)) && node.questionToken !== undefined) ||
    ts.isOptionalTypeNode(node) ||
    (ts.isMappedTypeNode(node) && node.questionToken !== undefined && node.questionToken.kind !== ts.SyntaxKind.MinusToken)
  );
}

/**
 * Whether `node`, the type of a required argument or a part of it, carries the type parameter
 * `name`: it names it somewhere else than in a part a caller's value may leave out. A union
 * carries it only if each of its members does (`O | undefined` lets a caller pass `undefined`
 * and name any `O`), an {@link optional} part never does, nor `NoInfer<…>`, which TypeScript
 * does not infer from. A name in a position no value fixes, a callback's argument
 * (`(value: T) => boolean`), still counts as carried (#24 step 209).
 */
function carries(node: ts.Node, name: string): boolean {
  return ts.isUnionTypeNode(node)
    ? node.types.every((member) => carries(member, name))
    : !referenced(node, "NoInfer") &&
        !optional(node) &&
        (referenced(node, name) || (node.forEachChild((child) => carries(child, name) || undefined) ?? false));
}

/**
 * Whether `parameter` is an argument every call passes: not `this` (no argument), not
 * optional, not defaulted and not a rest argument (which may be empty).
 */
function required(parameter: ts.ParameterDeclaration): boolean {
  const isThis = ts.isIdentifier(parameter.name) && parameter.name.text === "this";
  return !isThis && parameter.questionToken === undefined && parameter.initializer === undefined && parameter.dotDotDotToken === undefined;
}

/** A signature a caller calls, and the name it is called by. */
interface Callable {
  /** The name, as the message says it. */
  readonly name: string;
  /** The signature. */
  readonly signature: ts.SignatureDeclarationBase;
}

/** Whether `declaration` is a static method, whose overloads are apart from the instance's of the same name. */
function isStatic(declaration: ts.FunctionDeclaration | ts.MethodDeclaration): boolean {
  return ts.isMethodDeclaration(declaration) && has(declaration, ts.SyntaxKind.StaticKeyword);
}

/**
 * Whether a declaration among `siblings` is the implementation behind overloads: it has a
 * body, and another declaration of the same name, static or not as it is, has none (an unnamed
 * default export's overloads share the absent name). A caller never calls it. The names of the
 * bodiless declarations are gathered once per scope.
 */
function implementations(siblings: readonly ts.Node[]): (declaration: ts.FunctionDeclaration | ts.MethodDeclaration) => boolean {
  const statics = new Set<string | undefined>();
  const owns = new Set<string | undefined>();
  for (const sibling of siblings) {
    if ((ts.isFunctionDeclaration(sibling) || ts.isMethodDeclaration(sibling)) && sibling.body === undefined) {
      (isStatic(sibling) ? statics : owns).add(sibling.name?.getText());
    }
  }
  return (declaration) => declaration.body !== undefined && (isStatic(declaration) ? statics : owns).has(declaration.name?.getText());
}

/** The public methods, static and instance, of the exported class `declaration`, named `<class>.<method>`. */
function methods(declaration: ts.ClassDeclaration): Callable[] {
  const owner = declaration.name?.text ?? "default";
  const implementation = implementations(declaration.members);
  return declaration.members.filter(ts.isMethodDeclaration).flatMap((method) => {
    const hidden = has(method, ts.SyntaxKind.PrivateKeyword) || has(method, ts.SyntaxKind.ProtectedKeyword) || ts.isPrivateIdentifier(method.name);
    return hidden || implementation(method) ? [] : [{ name: `${owner}.${method.name.getText()}`, signature: method }];
  });
}

/** What {@link declared} reads a statement against: the file's statements, and its implementations behind overloads. */
interface Scope {
  /** The file's statements, where an alias's name is resolved. */
  readonly statements: readonly ts.Statement[];
  /** Whether a function declaration of the file is an implementation behind overloads. */
  readonly implementation: (declaration: ts.FunctionDeclaration) => boolean;
}

/**
 * The callables `statement`, a statement of `scope`, declares under a name `wanted` keeps
 * (`default` for a default export without one).
 *
 * One chain of `else if`, never an early `return` in an `if` without `else`: the form whose
 * branches a merge of two copies of this file counted right, where it gave the implicit
 * `else` of such an `if` a negative count (#24 step 286, under vitest 5.1.0). The package's
 * tests load one copy (`vitest.config.ts`), so either form is measured; the chain costs
 * nothing and stays measured should a second copy return.
 */
function declared(statement: ts.Statement, scope: Scope, wanted: (name: string) => boolean): Callable[] {
  if (ts.isFunctionDeclaration(statement)) {
    const name = statement.name?.text ?? "default";
    return !wanted(name) || scope.implementation(statement) ? [] : [{ name, signature: statement }];
  } else if (ts.isClassDeclaration(statement)) {
    // A class without a name is a default export, the one form that declares one, so it is
    // always read.
    return statement.name === undefined || wanted(statement.name.text) ? methods(statement) : [];
  } else if (ts.isVariableStatement(statement)) {
    return statement.declarationList.declarations.flatMap((variable) => {
      const name = variable.name.getText();
      return wanted(name) ? held(name, variable, scope, new Set()) : [];
    });
  } else {
    return [];
  }
}

/** `expression` without the parentheses and `satisfies` clauses around it, which call nothing. */
function unwrapped(expression: ts.Expression): ts.Expression {
  return ts.isParenthesizedExpression(expression) || ts.isSatisfiesExpression(expression) ? unwrapped(expression.expression) : expression;
}

/**
 * The callables a caller calls through `variable`, named `name`: the signatures of its declared
 * type when it has one written as a function type or a type literal's call signatures, what a
 * caller calls whatever the initializer declares; else those of its initializer ({@link valued}).
 * A declared type of another form (a named type) is not resolved (#24 step 306).
 */
function held(name: string, variable: ts.VariableDeclaration, scope: Scope, seen: ReadonlySet<ts.Node>): Callable[] {
  const type = variable.type;
  if (type === undefined) {
    return valued(name, variable.initializer, scope, seen);
  } else if (ts.isFunctionTypeNode(type)) {
    return [{ name, signature: type }];
  } else if (ts.isTypeLiteralNode(type)) {
    return type.members.filter(ts.isCallSignatureDeclaration).map((signature) => ({ name, signature }));
  } else {
    return [];
  }
}

/**
 * The callables `name` holds when `value`, its initializer or its default export, is a function,
 * or the name of a function or a variable the file declares (an alias), read as that one is
 * read: a function's overloads, never its implementation. A name `seen` already holds (an alias
 * of itself, two aliases of each other) and a name the file does not declare (an import) give
 * none (#24 step 306).
 */
function valued(name: string, value: ts.Expression | undefined, scope: Scope, seen: ReadonlySet<ts.Node>): Callable[] {
  const inner = value === undefined ? undefined : unwrapped(value);
  if (inner === undefined) {
    return [];
  } else if (ts.isArrowFunction(inner) || ts.isFunctionExpression(inner)) {
    return [{ name, signature: inner }];
  } else if (ts.isIdentifier(inner)) {
    return aliased(name, inner.text, scope, seen);
  } else {
    return [];
  }
}

/** The callables an alias `name` of the file's own `target` holds, `seen` the declarations already followed. */
function aliased(name: string, target: string, scope: Scope, seen: ReadonlySet<ts.Node>): Callable[] {
  return scope.statements.flatMap((statement) => {
    if (ts.isFunctionDeclaration(statement)) {
      return statement.name?.text === target && !scope.implementation(statement) ? [{ name, signature: statement }] : [];
    } else if (ts.isVariableStatement(statement)) {
      return statement.declarationList.declarations
        .filter((variable) => variable.name.getText() === target && !seen.has(variable))
        .flatMap((variable) => held(name, variable, scope, new Set([...seen, variable])));
    } else {
      return [];
    }
  });
}

/**
 * The local names `source` exports without the `export` keyword on their declaration: by a
 * list of its own (`export { load, read as reader }`, never one re-exported from another
 * module) or as its default (`export default load`).
 */
function listed(source: ts.SourceFile): ReadonlySet<string> {
  const lists = source.statements.filter((statement) => ts.isExportDeclaration(statement) && statement.moduleSpecifier === undefined).flatMap(specified);
  const defaults = source.statements
    .filter(ts.isExportAssignment)
    .map((assignment) => assignment.expression)
    .filter(ts.isIdentifier)
    .map((identifier) => identifier.text);
  return new Set([...lists, ...defaults]);
}

/** The local name of each export specifier within `node` (`read` of `read as reader`). */
function specified(node: ts.Node): string[] {
  return ts.isExportSpecifier(node) ? [(node.propertyName ?? node.name).text] : children(node).flatMap(specified);
}

/** The children of `node`, in order. */
function children(node: ts.Node): ts.Node[] {
  const found: ts.Node[] = [];
  node.forEachChild((child) => {
    found.push(child);
  });
  return found;
}

/** Whether `statement` carries the `export` keyword. */
function exportedHere(statement: ts.Statement): boolean {
  return ts.canHaveModifiers(statement) && has(statement, ts.SyntaxKind.ExportKeyword);
}

/** Every type parameter of an exported callable of `source` no required argument carries, with its callable. */
function uninferred(source: ts.SourceFile): { readonly parameter: ts.TypeParameterDeclaration; readonly callable: string }[] {
  const names = listed(source);
  const scope: Scope = { statements: source.statements, implementation: implementations(source.statements) };
  return source.statements
    .flatMap((statement) =>
      // A default export of a bare name is read under that name, by the list `names` holds.
      ts.isExportAssignment(statement)
        ? ts.isIdentifier(statement.expression)
          ? []
          : valued("default", statement.expression, scope, new Set())
        : declared(statement, scope, (name) => exportedHere(statement) || names.has(name)),
    )
    .flatMap(({ name, signature }) =>
      (signature.typeParameters ?? [])
        .filter((parameter) => !signature.parameters.some((argument) => required(argument) && argument.type !== undefined && carries(argument.type, parameter.name.text)))
        .map((parameter) => ({ parameter, callable: name })),
    );
}

/** The rule: reports each type parameter {@link uninferred} finds, at its name. */
export const inferredRule: Rule.RuleModule = {
  meta: { type: "problem", schema: [], docs: { description: "Infer every type parameter of an exported callable from a required argument." } },
  create(context) {
    return {
      Program() {
        const code = context.sourceCode;
        // No script kind: the compiler takes it from the file's name, so that a `.tsx` file is read with its JSX.
        const source = ts.createSourceFile(context.filename, code.text, ts.ScriptTarget.Latest, true);
        for (const { parameter, callable } of uninferred(source)) {
          const start = code.getLocFromIndex(parameter.name.getStart(source));
          const end = code.getLocFromIndex(parameter.name.getEnd());
          context.report({ loc: { start, end }, message: inferredMessage(parameter.name.text, callable) });
        }
      },
    };
  },
};
