package com.auraisle.companion;

import com.auraisle.companion.IAuraClipCallback;

interface IAuraUserService {
    void destroy() = 16777114;
    void exit() = 1;
    String readClipboard() = 2;
    boolean writeClipboard(String text) = 3;
    boolean registerClipCallback(IAuraClipCallback cb) = 4;
    void unregisterClipCallback() = 5;
    String execShell(String cmd) = 6;
}
