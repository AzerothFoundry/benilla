// Compare the old and corrected transparency modes using the real Windows DXGI API.
#include <windows.h>
#include <dxgi1_5.h>
#include <d3d12.h>
#include <stdio.h>
int main() {
    IDXGIFactory2* factory = nullptr;
    HRESULT hr = CreateDXGIFactory2(0, __uuidof(IDXGIFactory2), (void**)&factory);
    if (FAILED(hr)) { printf("CreateDXGIFactory2: 0x%08lx\n", (unsigned long)hr); return 2; }
    ID3D12Device* device = nullptr;
    hr = D3D12CreateDevice(nullptr, D3D_FEATURE_LEVEL_11_0, __uuidof(ID3D12Device), (void**)&device);
    if (FAILED(hr)) { printf("D3D12CreateDevice: 0x%08lx\n", (unsigned long)hr); factory->Release(); return 2; }
    ID3D12CommandQueue* queue = nullptr;
    D3D12_COMMAND_QUEUE_DESC queueDesc = {};
    queueDesc.Type = D3D12_COMMAND_LIST_TYPE_DIRECT;
    hr = device->CreateCommandQueue(&queueDesc, __uuidof(ID3D12CommandQueue), (void**)&queue);
    if (FAILED(hr)) { printf("CreateCommandQueue: 0x%08lx\n", (unsigned long)hr); device->Release(); factory->Release(); return 2; }
    BOOL tearing = FALSE;
    IDXGIFactory5* factory5 = nullptr;
    if (SUCCEEDED(factory->QueryInterface(__uuidof(IDXGIFactory5), (void**)&factory5))) {
        factory5->CheckFeatureSupport(DXGI_FEATURE_PRESENT_ALLOW_TEARING, &tearing, sizeof(tearing));
        factory5->Release();
    }
    bool corrected = false;
    for (int i = 0; i < 4; ++i) {
        DXGI_SWAP_CHAIN_DESC1 desc = {};
        desc.Width = 640; desc.Height = 480; desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
        desc.SampleDesc.Count = 1; desc.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT; desc.BufferCount = 3;
        desc.Scaling = DXGI_SCALING_STRETCH;
        desc.SwapEffect = i == 2 ? DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL : DXGI_SWAP_EFFECT_FLIP_DISCARD;
        desc.AlphaMode = i == 0 ? DXGI_ALPHA_MODE_STRAIGHT : DXGI_ALPHA_MODE_PREMULTIPLIED;
        desc.Flags = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
        if (tearing && i != 3) desc.Flags |= DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING;
        IDXGISwapChain1* swap = nullptr;
        hr = factory->CreateSwapChainForComposition(queue, &desc, nullptr, &swap);
        printf("alpha=%s effect=%s flags=0x%x hr=0x%08lx\n", i == 0 ? "straight(old)" : "premultiplied(fixed)", i == 2 ? "flip_sequential" : "flip_discard", desc.Flags, (unsigned long)hr);
        if (i == 1 && SUCCEEDED(hr)) {
            ID3D12Resource* buffer = nullptr;
            HRESULT acquired = swap->GetBuffer(0, __uuidof(ID3D12Resource), (void**)&buffer);
            if (SUCCEEDED(acquired)) {
                HRESULT held = swap->ResizeBuffers(3, 800, 600, desc.Format, desc.Flags);
                printf("resize_with_held_buffer hr=0x%08lx (expected invalid call)\n", (unsigned long)held);
                buffer->Release();
                HRESULT released = swap->ResizeBuffers(3, 800, 600, desc.Format, desc.Flags);
                printf("resize_after_release hr=0x%08lx (expected success)\n", (unsigned long)released);
                corrected = SUCCEEDED(released);
            }
        }
        if (swap) swap->Release();
    }
    queue->Release(); device->Release(); factory->Release();
    return corrected ? 0 : 1;
}
