import manifest from "./package.json" with { type: "json" };

/** Reads a file, as Node's `readFileSync` does. */
declare function readFileSync(path: URL | string, encoding: "utf8"): string;

/** The variables of the process, as Node's `process.env`. */
declare const process: { readonly env: Readonly<Record<string, string | undefined>> };

/** Every form that names a package's manifest, or a variable npm sets from it: twelve refusals. */
export async function reads(directory: string): Promise<readonly unknown[]> {
  return [
    // An import, static (above) and dynamic.
    manifest,
    await import("./package.json"),
    // A file read, through a URL, a template and a path joined.
    readFileSync(new URL("../package.json", import.meta.url), "utf8"),
    readFileSync(`${directory}/package.json`, "utf8"),
    readFileSync([directory, "package.json"].join("/"), "utf8"),
    // A bundler's query or a fragment after the name: an import, a URL and a template.
    await import("./package.json?raw"),
    new URL("../package.json?url", import.meta.url),
    readFileSync(`${directory}/package.json#x`, "utf8"),
    // The variables npm sets from it: by a string, a template and a name.
    process.env["npm_package_version"],
    process.env[`npm_package_name`],
    process.env.npm_package_description,
  ];
}

/** A bundler's define of the version, read from npm's variable. */
export const define = { VERSION: JSON.stringify(process.env["npm_package_version"]) };
