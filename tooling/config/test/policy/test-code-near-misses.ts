// Code that is no test code, opening what only looks like test code: each is accepted.
import "./worklet/testing.ts";
import "../protest/a.ts";
import "@playwright/test";
import "@testing-library/react";
import "vitest/config";

/** A module named like a test word, as a URL a bundler follows. */
export const url = new URL("./latest.ts", import.meta.url);
