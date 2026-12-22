function App() {
  return (
    <main className="flex h-screen w-screen flex-col items-center justify-center bg-[#0B0C10] text-zinc-100">
      <div className="rounded-2xl border border-white/[0.08] bg-[#12141A] px-8 py-6 text-center shadow-2xl">
        <h1 className="font-sans text-2xl font-semibold tracking-tight text-white">
          Vinyl P2P
        </h1>
        <p className="mt-2 font-mono text-xs text-zinc-400">
          Tauri v2 · React 19 · Tailwind v4 · Rust + Iroh
        </p>
      </div>
    </main>
  );
}

export default App;
