import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { AnalysisCoverageBanner } from "@/components/shared/AnalysisCoverageBanner";
import type { AnalysisCoverageDto } from "@/types/api";

const noSupported: AnalysisCoverageDto = {
  analysis_status: "NoSupportedFiles",
  supported_languages: ["rust", "javascript", "typescript"],
  total_changed_files: 2,
  analyzed_file_count: 0,
  unsupported_file_count: 2,
  language_counts: [
    {
      language: "python",
      changed_count: 1,
      analyzed_count: 0,
      unsupported_count: 1,
    },
    {
      language: "css",
      changed_count: 1,
      analyzed_count: 0,
      unsupported_count: 1,
    },
  ],
  unsupported_files: [
    {
      old_path: "app.py",
      new_path: "app.py",
      status: "Modified",
      extension: "py",
      detected_language: "python",
      reason:
        "File type '.py' (python) is not currently supported by ChangeLens static analyzers.",
    },
    {
      old_path: "styles.css",
      new_path: "styles.css",
      status: "Modified",
      extension: "css",
      detected_language: "css",
      reason:
        "File type '.css' (css) is not currently supported by ChangeLens static analyzers.",
    },
  ],
};

describe("AnalysisCoverageBanner", () => {
  it("expands unsupported files by default for NoSupportedFiles", () => {
    render(<AnalysisCoverageBanner coverage={noSupported} />);
    expect(
      screen.getByText(/No Supported Files Analyzed/i),
    ).toBeInTheDocument();
    expect(screen.getByText(/0\/2 files analyzed/i)).toBeInTheDocument();
    expect(screen.getByText("app.py")).toBeInTheDocument();
    expect(screen.getByText("styles.css")).toBeInTheDocument();
    expect(
      screen.getByText(/marked Unavailable rather than zero/i),
    ).toBeInTheDocument();
  });

  it("toggles unsupported files list for Partial coverage", () => {
    render(
      <AnalysisCoverageBanner
        coverage={{
          analysis_status: "Partial",
          supported_languages: ["rust", "javascript", "typescript"],
          total_changed_files: 21,
          analyzed_file_count: 20,
          unsupported_file_count: 1,
          language_counts: [
            {
              language: "javascript",
              changed_count: 20,
              analyzed_count: 20,
              unsupported_count: 0,
            },
            {
              language: "css",
              changed_count: 1,
              analyzed_count: 0,
              unsupported_count: 1,
            },
          ],
          unsupported_files: [
            {
              old_path: "frontend/src/index.css",
              new_path: "frontend/src/index.css",
              status: "Modified",
              extension: "css",
              detected_language: "css",
              reason:
                "File type '.css' (css) is not currently supported by ChangeLens static analyzers.",
            },
          ],
        }}
      />,
    );

    expect(screen.getByText(/Partial Language Coverage/i)).toBeInTheDocument();
    expect(screen.getByText(/20\/21 files analyzed/i)).toBeInTheDocument();
    expect(
      screen.queryByText("frontend/src/index.css"),
    ).not.toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: /Show 1 unsupported/i }),
    );
    expect(screen.getByText("frontend/src/index.css")).toBeInTheDocument();
  });

  it("hides Complete banner in compact mode", () => {
    const { container } = render(
      <AnalysisCoverageBanner
        compact
        coverage={{
          analysis_status: "Complete",
          supported_languages: ["rust", "javascript", "typescript"],
          total_changed_files: 3,
          analyzed_file_count: 3,
          unsupported_file_count: 0,
          language_counts: [],
          unsupported_files: [],
        }}
      />,
    );
    expect(container).toBeEmptyDOMElement();
  });

  it("renders structured parse/read diagnostics even when status is Complete", () => {
    render(
      <AnalysisCoverageBanner
        compact
        coverage={{
          analysis_status: "Complete",
          supported_languages: ["rust", "javascript", "typescript"],
          total_changed_files: 1,
          analyzed_file_count: 1,
          unsupported_file_count: 0,
          language_counts: [],
          unsupported_files: [],
          diagnostics: [
            {
              file: "src/broken.js",
              stage: "syntax",
              category: "SyntaxError",
              message: "Source contains syntax errors; extracted symbols and calls may be incomplete.",
            },
          ],
        }}
      />,
    );
    expect(screen.getByText(/Analysis Diagnostics \(1\)/i)).toBeInTheDocument();
    expect(screen.getByText("src/broken.js")).toBeInTheDocument();
    expect(screen.getByText("SyntaxError")).toBeInTheDocument();
  });
});
