import {
  createContext,
  useCallback,
  useContext,
  useState,
  type ReactNode,
} from "react";
import {
  addHistoryEntry,
  clearHistoryStorage,
  deleteHistoryEntry,
  loadHistory,
  loadRecentRepos,
  removeRecentRepo,
  saveRecentRepo,
} from "@/lib/storage";
import type { AnalyzeApiRequest, AnalyzeApiResponse } from "@/types/api";
import type { SelectedEvidence } from "@/types/evidence";
import type {
  AnalysisHistoryEntry,
  GitHubHistoryMeta,
  RecentRepoEntry,
} from "@/types/workspace";

interface WorkspaceContextValue {
  form: Required<AnalyzeApiRequest>;
  setForm: (next: Required<AnalyzeApiRequest>) => void;
  updateForm: (patch: Partial<Required<AnalyzeApiRequest>>) => void;
  activeResult: AnalyzeApiResponse | null;
  activeHistoryId: string | null;
  selectedEvidence: SelectedEvidence | null;
  openEvidence: (evidence: SelectedEvidence) => void;
  closeEvidence: () => void;
  recentRepos: RecentRepoEntry[];
  history: AnalysisHistoryEntry[];
  recordSuccess: (
    request: Required<AnalyzeApiRequest>,
    response: AnalyzeApiResponse,
    github?: GitHubHistoryMeta,
  ) => AnalysisHistoryEntry;
  openHistoryEntry: (entry: AnalysisHistoryEntry) => boolean;
  deleteHistory: (id: string) => void;
  clearHistory: () => void;
  removeRepo: (path: string) => void;
  clearActiveResult: () => void;
}

const WorkspaceContext = createContext<WorkspaceContextValue | null>(null);

function createInitialForm(
  recentRepos: RecentRepoEntry[],
): Required<AnalyzeApiRequest> {
  return {
    repo_path: recentRepos[0]?.path ?? "",
    base_ref: "HEAD~1",
    target_ref: "HEAD",
    include_graph: true,
    include_risk: true,
  };
}

export function WorkspaceProvider({ children }: { children: ReactNode }) {
  const [recentRepos, setRecentRepos] = useState<RecentRepoEntry[]>(() =>
    loadRecentRepos(),
  );
  const [history, setHistory] = useState<AnalysisHistoryEntry[]>(() =>
    loadHistory(),
  );
  const [form, setFormState] = useState<Required<AnalyzeApiRequest>>(() =>
    createInitialForm(loadRecentRepos()),
  );
  const [activeResult, setActiveResult] = useState<AnalyzeApiResponse | null>(
    null,
  );
  const [activeHistoryId, setActiveHistoryId] = useState<string | null>(null);
  const [selectedEvidence, setSelectedEvidence] =
    useState<SelectedEvidence | null>(null);

  const openEvidence = useCallback((evidence: SelectedEvidence) => {
    setSelectedEvidence(evidence);
  }, []);

  const closeEvidence = useCallback(() => {
    setSelectedEvidence(null);
  }, []);

  const setForm = useCallback((next: Required<AnalyzeApiRequest>) => {
    setFormState({
      ...next,
      include_risk: next.include_graph ? next.include_risk : false,
    });
  }, []);

  const updateForm = useCallback(
    (patch: Partial<Required<AnalyzeApiRequest>>) => {
      setFormState((prev) => {
        const merged = { ...prev, ...patch };
        if (!merged.include_graph) {
          merged.include_risk = false;
        }
        return merged;
      });
    },
    [],
  );

  const recordSuccess = useCallback(
    (
      request: Required<AnalyzeApiRequest>,
      response: AnalyzeApiResponse,
      github?: GitHubHistoryMeta,
    ) => {
      const normalizedReq: Required<AnalyzeApiRequest> = {
        repo_path: request.repo_path.trim(),
        base_ref: request.base_ref.trim(),
        target_ref: request.target_ref.trim(),
        include_graph: request.include_graph,
        include_risk: request.include_graph ? request.include_risk : false,
      };
      const updatedRepos = saveRecentRepo(normalizedReq.repo_path);
      const { entry, history: updatedHistory } = addHistoryEntry(
        normalizedReq,
        response,
        github,
      );

      setRecentRepos(updatedRepos);
      setHistory(updatedHistory);
      setFormState(normalizedReq);
      setActiveResult(response);
      setActiveHistoryId(entry.id);
      setSelectedEvidence(null);
      return entry;
    },
    [],
  );

  const openHistoryEntry = useCallback((entry: AnalysisHistoryEntry) => {
    setFormState({
      ...entry.request,
      include_risk: entry.request.include_graph
        ? entry.request.include_risk
        : false,
    });
    if (!entry.response) {
      return false;
    }
    setActiveResult(entry.response);
    setActiveHistoryId(entry.id);
    setSelectedEvidence(null);
    return true;
  }, []);

  const deleteHistory = useCallback(
    (id: string) => {
      setHistory(deleteHistoryEntry(id));
      if (activeHistoryId === id) {
        setActiveHistoryId(null);
      }
    },
    [activeHistoryId],
  );

  const clearHistory = useCallback(() => {
    setHistory(clearHistoryStorage());
    setActiveHistoryId(null);
  }, []);

  const removeRepo = useCallback((path: string) => {
    setRecentRepos(removeRecentRepo(path));
  }, []);

  const clearActiveResult = useCallback(() => {
    setActiveResult(null);
    setActiveHistoryId(null);
    setSelectedEvidence(null);
  }, []);

  return (
    <WorkspaceContext.Provider
      value={{
        form,
        setForm,
        updateForm,
        activeResult,
        activeHistoryId,
        selectedEvidence,
        openEvidence,
        closeEvidence,
        recentRepos,
        history,
        recordSuccess,
        openHistoryEntry,
        deleteHistory,
        clearHistory,
        removeRepo,
        clearActiveResult,
      }}
    >
      {children}
    </WorkspaceContext.Provider>
  );
}

export function useWorkspace(): WorkspaceContextValue {
  const ctx = useContext(WorkspaceContext);
  if (!ctx) {
    throw new Error("useWorkspace must be used inside WorkspaceProvider");
  }
  return ctx;
}
