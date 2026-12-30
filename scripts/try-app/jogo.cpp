// A small full-screen DirectX 11 program to try Vektor with: 100 frames a second,
// an 80 ms stutter every 2 s and, at the end, a normal exit or a real crash.
// Usage: jogo.exe <seconds> [crash|exit] [window]
#include <windows.h>
#include <d3d11.h>
#include <initializer_list>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#pragma comment(lib, "advapi32")
#pragma comment(lib, "d3d11")
#pragma comment(lib, "user32")
#pragma comment(lib, "winmm")

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) { return DefWindowProcW(h, m, w, l); }

static double now() {
  LARGE_INTEGER t, f;
  QueryPerformanceCounter(&t);
  QueryPerformanceFrequency(&f);
  return (double)t.QuadPart / (double)f.QuadPart;
}

// One line per start, whoever started it: command line, priority and whether it is an administrator.
static void sign_in() {
  HANDLE t = 0;
  DWORD n = 0, up = 0, label[64] = {};
  OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &t);
  GetTokenInformation(t, TokenElevation, &up, sizeof up, &n);
  GetTokenInformation(t, TokenIntegrityLevel, label, sizeof label, &n);
  PSID sid = ((TOKEN_MANDATORY_LABEL *)label)->Label.Sid;
  FILE *f = fopen("C:\\teste\\arranques.txt", "a");
  if (!f) return;
  fprintf(f, "prioridade %#lx, elevado %lu, integridade %#lx: %ls\n", GetPriorityClass(GetCurrentProcess()), up,
          sid ? *GetSidSubAuthority(sid, 0) : 0, GetCommandLineW());
  fclose(f);
}

int WINAPI WinMain(HINSTANCE inst, HINSTANCE, LPSTR, int) {
  sign_in();
  double secs = __argc > 1 ? atof(__argv[1]) : 10;
  bool crash = __argc > 2 && !strcmp(__argv[2], "crash");
  bool window = __argc > 3;
  // The build server hands its programs a mode in which Windows does not report crashes.
  SetErrorMode(0);
  WNDCLASSW wc = {};
  wc.lpfnWndProc = proc;
  wc.hInstance = inst;
  wc.lpszClassName = L"jogo";
  RegisterClassW(&wc);
  HWND h = CreateWindowExW(0, L"jogo", L"Jogo de teste", window ? WS_OVERLAPPEDWINDOW : WS_POPUP, 0, 0,
                           window ? 400 : GetSystemMetrics(SM_CXSCREEN), window ? 300 : GetSystemMetrics(SM_CYSCREEN), 0, 0, inst, 0);
  ShowWindow(h, window ? SW_SHOWNOACTIVATE : SW_SHOW);
  if (!window) SetForegroundWindow(h);

  DXGI_SWAP_CHAIN_DESC d = {};
  d.BufferCount = 2;
  d.BufferDesc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
  d.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
  d.OutputWindow = h;
  d.SampleDesc.Count = 1;
  d.Windowed = TRUE;
  d.SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD;
  IDXGISwapChain *sc = 0;
  ID3D11Device *dev = 0;
  ID3D11DeviceContext *ctx = 0;
  HRESULT r = E_FAIL;
  for (D3D_DRIVER_TYPE t : {D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP})
    if (FAILED(r)) r = D3D11CreateDeviceAndSwapChain(0, t, 0, 0, 0, 0, D3D11_SDK_VERSION, &d, &sc, &dev, 0, &ctx);
  if (FAILED(r)) return 77;

  timeBeginPeriod(1);
  double start = now(), next = start, last = start;
  while (now() - start < secs) {
    MSG m;
    while (PeekMessageW(&m, 0, 0, 0, PM_REMOVE)) {
      TranslateMessage(&m);
      DispatchMessageW(&m);
    }
    if (now() - last > 2) {
      last = now();
      while (now() - last < 0.08) {}
    }
    ID3D11Texture2D *back = 0;
    ID3D11RenderTargetView *rt = 0;
    if (SUCCEEDED(sc->GetBuffer(0, __uuidof(ID3D11Texture2D), (void **)&back)) && SUCCEEDED(dev->CreateRenderTargetView(back, 0, &rt))) {
      float c[4] = {0, (float)((now() - start) / secs), 0.5f, 1};
      ctx->ClearRenderTargetView(rt, c);
    }
    if (rt) rt->Release();
    if (back) back->Release();
    sc->Present(0, 0);
    next += 0.01;
    if (next < now()) next = now();
    while (now() < next) Sleep(1);
  }
  if (crash) *(volatile int *)0 = 1;
  return 0;
}
