# Run as Administrator to open DeskLink ports in Windows Defender Firewall
$rules = @(
    @{ Name = "DeskLink Signaling Server (TCP 9000)"; Protocol = "TCP"; Port = "9000" },
    @{ Name = "DeskLink STUN/TURN (TCP 3478)"; Protocol = "TCP"; Port = "3478" },
    @{ Name = "DeskLink STUN/TURN (UDP 3478)"; Protocol = "UDP"; Port = "3478" }
)

foreach ($r in $rules) {
    if (-not (Get-NetFirewallRule -DisplayName $r.Name -ErrorAction SilentlyContinue)) {
        New-NetFirewallRule -DisplayName $r.Name -Direction Inbound -Action Allow -Protocol $r.Protocol -LocalPort $r.Port | Out-Null
        Write-Host "[+] Opened $($r.Name)"
    } else {
        Write-Host "[=] Already exists: $($r.Name)"
    }
}
