$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$secretDirectory = Join-Path $projectRoot '.secrets'
$tokenPath = Join-Path $secretDirectory 'admin-token'
New-Item -ItemType Directory -Path $secretDirectory -Force | Out-Null
if (-not (Test-Path -LiteralPath $tokenPath)) {
    $randomBytes = [byte[]]::new(48)
    [System.Security.Cryptography.RandomNumberGenerator]::Fill($randomBytes)
    [System.IO.File]::WriteAllText($tokenPath, [Convert]::ToHexString($randomBytes).ToLowerInvariant())
    if ($IsWindows) {
        $acl = Get-Acl -LiteralPath $tokenPath
        $acl.SetAccessRuleProtection($true, $false)
        $identity = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
        $rule = [System.Security.AccessControl.FileSystemAccessRule]::new($identity, 'FullControl', 'Allow')
        $acl.AddAccessRule($rule)
        Set-Acl -LiteralPath $tokenPath -AclObject $acl
    }
    Write-Host '已生成本地管理员密钥；未在终端输出。'
} else {
    Write-Host '沿用现有本地管理员密钥。'
}
Write-Host "密钥文件：$tokenPath"
Write-Host '登录时从文件复制密钥。请不要把密钥提交到仓库或发到聊天中。'
