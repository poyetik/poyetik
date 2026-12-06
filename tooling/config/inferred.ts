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
// default, and the public methods of the classes it exports so. It does not read yet a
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

/**
 * Whether `declaration` is the implementation behind overloads: it has a body, and another
 * declaration among `siblings` of the same name has none. A caller never calls it.
 */
function implementation(declaration: ts.FunctionDeclaration | ts.MethodDeclaration, siblings: readonly ts.Node[]): boolean {
  const key = declaration.name?.getText();
  return (
    declaration.body !== undefined &&
    siblings.some(
      (sibling) =>
        (ts.isFunctionDeclaration(sibling) || ts.isMethodDeclaration(sibling)) &&
        sibling.body === undefined &&
        sibling.name?.getText() === key &&
        (!ts.isMethodDeclaration(sibling) || has(sibling, ts.SyntaxKind.StaticKeyword) === has(declaration, ts.SyntaxKind.StaticKeyword)),
    )
  );
}

/** The public methods, static and instance, of the exported class `declaration`, named `<class>.<method>`. */
function methods(declaration: ts.ClassDeclaration): Callable[] {
  const owner = declaration.name?.text ?? "default";
  return declaration.members.filter(ts.isMethodDeclaration).flatMap((method) => {
    const hidden = has(method, ts.SyntaxKind.PrivateKeyword) || has(method, ts.SyntaxKind.ProtectedKeyword) || ts.isPrivateIdentifier(method.name);
    return hidden || implementation(method, declaration.members) ? [] : [{ name: `${owner}.${method.name.getText()}`, signature: method }];
  });
}

/**
 * The callables `statement`, a statement among `statements`, declares under a name `wanted`
 * keeps (`default` for a default export without one).
 *
 * One chain of `else if`, never an early `return` in an `if` without `else`: this file is
 * loaded twice under the package's tests (by Vite, and by ESLint through each package's
 * configuration), and the coverage merges the two copies. On 2026-11-29, under vitest 5.1.0,
 * the merge gave the implicit `else` of such an `if` a negative count, which failed the
 * coverage gate on code every test runs; that run was not recorded, and the chain costs
 * nothing, so it is kept on that observation rather than measured again.
 */
function declared(statement: ts.Statement, statements: readonly ts.Statement[], wanted: (name: string) => boolean): Callable[] {
  if (ts.isFunctionDeclaration(statement)) {
    const name = statement.name?.text ?? "default";
    return !wanted(name) || implementation(statement, statements) ? [] : [{ name, signature: statement }];
  } else if (ts.isClassDeclaration(statement)) {
    // A class without a name is a default export, the one form that declares one, so it is
    // always read.
    return statement.name === undefined || wanted(statement.name.text) ? methods(statement) : [];
  } else if (ts.isVariableStatement(statement)) {
    return statement.declarationList.declarations.flatMap((variable) => {
      const name = variable.name.getText();
      return wanted(name) ? valued(name, variable.initializer) : [];
    });
  } else {
    return [];
  }
}

/** `expression` without the parentheses and `satisfies` clauses around it, which call nothing. */
function unwrapped(expression: ts.Expression): ts.Expression {
  return ts.isParenthesizedExpression(expression) || ts.isSatisfiesExpression(expression) ? unwrapped(expression.expression) : expression;
}

/** The callable `name` holds when `value`, its initializer or its default export, is a function. */
function valued(name: string, value: ts.Expression | undefined): Callable[] {
  const inner = value === undefined ? undefined : unwrapped(value);
  return inner !== undefined && (ts.isArrowFunction(inner) || ts.isFunctionExpression(inner)) ? [{ name, signature: inner }] : [];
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

/** Every type parameter of an exported callable of `source` no required argument carries, with its callable. */
function uninferred(source: ts.SourceFile): { readonly parameter: ts.TypeParameterDeclaration; readonly callable: string }[] {
  const names = listed(source);
  return source.statements
    .flatMap((statement) => {
      const exported = ts.canHaveModifiers(statement) && has(statement, ts.SyntaxKind.ExportKeyword);
      const declaredHere = declared(statement, source.statements, (name) => exported || names.has(name));
      return ts.isExportAssignment(statement) ? valued("default", statement.expression) : declaredHere;
    })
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
