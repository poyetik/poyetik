// The policy's rule of inferred type parameters (CLAUDE.md, TypeScript): a type parameter of
// an exported function, or of a public method of an exported class, is inferred from a
// required argument, so that no caller names a type its value does not have. A parameter
// carried only by an optional, defaulted or rest argument, or by none, lets a caller name a
// type and pass nothing of it (`loadPatch<ProtectedOutput>(wasm, patch, 48_000)` would load a
// raw output typed as protected); the remedy is overloads, each naming its parameter only
// where a required argument carries it. typescript-eslint's `no-unnecessary-type-parameters`
// refuses neither form (measured 2026-11-29, #24 step 150), so the policy holds its own.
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

/** Whether `node` names the type parameter `name` anywhere in it. */
function names(node: ts.Node, name: string): boolean {
  const named = ts.isTypeReferenceNode(node) && ts.isIdentifier(node.typeName) && node.typeName.text === name;
  return named || (node.forEachChild((child) => names(child, name) || undefined) ?? false);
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
 * The callables `statement`, an exported statement among `statements`, declares.
 *
 * One chain of `else if`, never an early `return` in an `if` without `else`: this file is
 * loaded twice under the package's tests (by Vite, and by ESLint through each package's
 * configuration), and vitest's v8 coverage merges the two copies into negative counts on the
 * implicit `else` of such an `if` (measured 2026-11-29, vitest 5.1.0), failing the coverage
 * gate on code every test runs.
 */
function declared(statement: ts.Statement, statements: readonly ts.Statement[]): Callable[] {
  if (ts.isFunctionDeclaration(statement)) {
    return implementation(statement, statements) ? [] : [{ name: statement.name?.text ?? "default", signature: statement }];
  } else if (ts.isClassDeclaration(statement)) {
    return methods(statement);
  } else if (ts.isVariableStatement(statement)) {
    return statement.declarationList.declarations.flatMap((variable) => {
      const value = variable.initializer;
      return value !== undefined && (ts.isArrowFunction(value) || ts.isFunctionExpression(value)) ? [{ name: variable.name.getText(), signature: value }] : [];
    });
  } else {
    return [];
  }
}

/** Every type parameter of an exported callable of `source` no required argument carries, with its callable. */
function uninferred(source: ts.SourceFile): { readonly parameter: ts.TypeParameterDeclaration; readonly callable: string }[] {
  return source.statements
    .filter((statement) => ts.canHaveModifiers(statement) && has(statement, ts.SyntaxKind.ExportKeyword))
    .flatMap((statement) => declared(statement, source.statements))
    .flatMap(({ name, signature }) =>
      (signature.typeParameters ?? [])
        .filter((parameter) => !signature.parameters.some((argument) => required(argument) && argument.type !== undefined && names(argument.type, parameter.name.text)))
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
        const source = ts.createSourceFile(context.filename, code.text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
        for (const { parameter, callable } of uninferred(source)) {
          const start = code.getLocFromIndex(parameter.name.getStart(source));
          const end = code.getLocFromIndex(parameter.name.getEnd());
          context.report({ loc: { start, end }, message: inferredMessage(parameter.name.text, callable) });
        }
      },
    };
  },
};
