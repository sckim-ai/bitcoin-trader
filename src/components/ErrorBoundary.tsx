import { Component, type ErrorInfo, type ReactNode } from "react";

interface Props {
  children: ReactNode;
}

interface State {
  error: Error | null;
  componentStack: string | null;
}

/// 앱 전역 에러 경계. React 18 createRoot는 렌더 중 예외가 던져지면 루트 트리
/// 전체를 언마운트해 화면이 백지가 된다("페이지가 날아감"). 이 경계가 예외를
/// 가로채 복구 UI를 띄우고, 원인 규명을 위해 마지막 에러를 localStorage에 남긴다.
export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null, componentStack: null };

  static getDerivedStateFromError(error: Error): Partial<State> {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    // 콘솔 + localStorage 양쪽에 남긴다. 화면이 날아간 뒤에도 개발자 도구에서
    // last_render_error 키로 스택을 확인할 수 있어 진짜 throw 지점을 추적 가능.
    console.error("[ErrorBoundary]", error, info.componentStack);
    this.setState({ componentStack: info.componentStack ?? null });
    try {
      localStorage.setItem(
        "last_render_error",
        JSON.stringify({
          message: error.message,
          stack: error.stack,
          componentStack: info.componentStack,
          at: new Date().toISOString(),
        }),
      );
    } catch { /* storage full/blocked — 콘솔 로그로 충분 */ }
  }

  render() {
    const { error, componentStack } = this.state;
    if (!error) return this.props.children;

    return (
      <div className="flex items-center justify-center h-screen bg-[#09090b] p-6">
        <div className="bg-[#0c0c0f] border border-rose-500/20 rounded-2xl p-8 max-w-2xl w-full space-y-5">
          <div className="space-y-1.5">
            <h1 className="text-lg font-semibold text-rose-400">화면 렌더 중 오류가 발생했습니다</h1>
            <p className="text-xs text-zinc-500">
              작업 내용은 대부분 저장되어 있습니다. 아래 버튼으로 복구하세요.
            </p>
          </div>

          <div className="bg-[#141419] border border-[#1e1e26] rounded-lg p-3 overflow-auto max-h-64">
            <p className="text-xs text-rose-300 font-data break-words">{error.message}</p>
            {componentStack && (
              <pre className="text-[10px] text-zinc-600 mt-2 whitespace-pre-wrap font-data">
                {componentStack.trim()}
              </pre>
            )}
          </div>

          <div className="flex gap-2">
            <button
              onClick={() => this.setState({ error: null, componentStack: null })}
              className="flex-1 bg-amber-500/10 border border-amber-500/20 text-amber-500 rounded-lg px-4 py-2.5 text-sm font-medium hover:bg-amber-500/15 transition-colors"
            >
              다시 시도
            </button>
            <button
              onClick={() => window.location.reload()}
              className="flex-1 bg-[#141419] border border-[#1e1e26] text-zinc-300 rounded-lg px-4 py-2.5 text-sm font-medium hover:bg-[#1a1a20] transition-colors"
            >
              새로고침
            </button>
          </div>
        </div>
      </div>
    );
  }
}
