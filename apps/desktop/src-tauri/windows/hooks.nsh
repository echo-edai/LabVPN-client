; 安装程序是 32 位的，经 sysnative 才能启动 64 位 PowerShell，否则读不到 64 位进程的路径。
!define LABVPN_POWERSHELL `"$WINDIR\sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command`

; 安装和卸载前，关掉从安装目录启动的 LabVPN 和它的后台程序。
; 0.4.1 及更早的版本可能留下没退出的 mihomo 或 fdu-connect，占着文件，覆盖安装会报「无法写入」。
; 只认安装目录里的程序，别的软件自带的 mihomo 不受影响。
!macro LABVPN_CLOSE_RUNNING
  ; 目录用环境变量传递，路径里有空格或引号也不会出错。
  System::Call 'kernel32::SetEnvironmentVariable(t "LABVPN_DIR", t "$INSTDIR")'
  ; 特权程序由主程序带着退出，这里无权结束它，所以一直等到文件能写入，最多 10 秒。
  nsExec::Exec `${LABVPN_POWERSHELL} "\
    $$dir = $$env:LABVPN_DIR + '\'; \
    foreach ($$i in 1..40) { \
      Get-Process labvpn, labvpn-helper, mihomo, fdu-connect -ErrorAction SilentlyContinue | \
        Where-Object { $$_.Path -and $$_.Path.StartsWith($$dir, 'OrdinalIgnoreCase') } | \
        Stop-Process -Force -ErrorAction SilentlyContinue; \
      $$busy = Get-ChildItem -LiteralPath $$dir -Recurse -File -ErrorAction SilentlyContinue | \
        Where-Object { $$_.Name -ne 'uninstall.exe' } | \
        Where-Object { try { [IO.File]::Open($$_.FullName, 'Open', 'Write', 'None').Close() } catch { $$true } }; \
      if (!$$busy) { break }; \
      Start-Sleep -Milliseconds 250 \
    }"`
  Pop $0
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro LABVPN_CLOSE_RUNNING
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro LABVPN_CLOSE_RUNNING
  ; 系统代理还指向刚关掉的 LabVPN 时，浏览器会打不开任何网页，因此一并关闭。
  ; 端口仍有程序监听，说明是别的代理软件在用，不改。
  nsExec::Exec `${LABVPN_POWERSHELL} "\
    $$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings'; \
    $$proxy = Get-ItemProperty $$key; \
    if ($$proxy.ProxyEnable -eq 1 -and $$proxy.ProxyServer -match '^127\.0\.0\.1:(\d+)$$' -and \
        !(Get-NetTCPConnection -State Listen -LocalPort $$Matches[1] -ErrorAction SilentlyContinue)) { \
      Set-ItemProperty $$key ProxyEnable 0 \
    }"`
  Pop $0
!macroend
