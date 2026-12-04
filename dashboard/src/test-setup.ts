import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

afterEach(() => {
  cleanup();
  // What a test keeps in the browser's storage is not left for the next.
  window.localStorage.clear();
});
