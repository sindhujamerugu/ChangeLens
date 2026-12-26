import type {
  ImpactedFunctionDto,
  MatchedChangedFunctionDto,
  ModuleDiagnosticDto,
  SkippedChangeDto,
  UnresolvedCallDto,
} from "@/types/api";

export type SelectedEvidence =
  | { kind: "matched"; item: MatchedChangedFunctionDto }
  | {
      kind: "impacted";
      item: ImpactedFunctionDto;
      relationship: "direct" | "indirect";
    }
  | { kind: "unresolved"; item: UnresolvedCallDto }
  | { kind: "skipped"; item: SkippedChangeDto }
  | { kind: "diagnostic"; item: ModuleDiagnosticDto };
