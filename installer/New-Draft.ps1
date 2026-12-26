param([Parameter(Mandatory)][string]$Root)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\InstallerCore.ps1"
$tag = "v$InstallerVersion"
if ($env:GITHUB_REF -like 'refs/heads/release/*' -and $env:GITHUB_REF -cne "refs/heads/release/$tag") {
    throw "Release branch $env:GITHUB_REF disagrees with $tag"
}
if ($env:GITHUB_REF -like 'refs/tags/*' -and $env:GITHUB_REF -cne "refs/tags/$tag") {
    throw "Tag $env:GITHUB_REF disagrees with $tag"
}
if ($env:GITHUB_SHA -cnotmatch '^[0-9a-f]{40}$' -or $env:GITHUB_ACTIONS -ne 'true') { throw 'GitHub Actions commit required' }
& "$PSScriptRoot\Verify-Packages.ps1" -Root $Root
$files = @(
    "$Root\dist\MechrevoControl-$InstallerVersion.zip",
    "$Root\backend\dist\Mechrevo-$InstallerVersion.zip",
    "$Root\frontend\dist\MechrevoControl-Frontend-$InstallerVersion.zip",
    "$Root\SHA256SUMS.txt"
)
$notes = [IO.File]::ReadAllText("$PSScriptRoot\..\docs\release-$tag.md")
$run = "$env:GITHUB_SERVER_URL/$env:GITHUB_REPOSITORY/actions/runs/$env:GITHUB_RUN_ID"
$notes = $notes.Replace('@@COMMIT@@',$env:GITHUB_SHA).Replace('@@WINDOWS_RUN@@',$run)
$rows = foreach ($line in [IO.File]::ReadAllLines($files[3])) {
    $hash,$name = $line -split '  ',2
    '| ' + $name + ' | ' + $hash + ' |'
}
$notes = $notes.Replace('@@SHA256@@',($rows -join [Environment]::NewLine))
$body = Join-Path $env:RUNNER_TEMP 'mechrevo-release.md'
[IO.File]::WriteAllText($body,$notes,[Text.UTF8Encoding]::new($false))
$title = "Mechrevo-Control $tag"
function Invoke-GitHub([string[]]$Arguments) {
    $output = & gh @Arguments
    if ($LASTEXITCODE) { throw "GitHub CLI failed ($LASTEXITCODE) for $($Arguments[0])" }
    $output
}
# A branch-based draft should never point at a different existing public tag.
$refs = Invoke-GitHub @('api',"repos/$env:GITHUB_REPOSITORY/git/matching-refs/tags/$tag")
$tagRef = @(ConvertFrom-Json ($refs -join [Environment]::NewLine) | ForEach-Object { $_ } | Where-Object { $_.ref -ceq "refs/tags/$tag" })
if ($tagRef.Count) {
    $commit = Invoke-GitHub @('api',"repos/$env:GITHUB_REPOSITORY/commits/$tag",'--jq','.sha')
    if ($commit -cne $env:GITHUB_SHA) { throw "Tag $tag belongs to another commit" }
}
# The releases list includes drafts with this job's write-scoped token.
$all = Invoke-GitHub @('api','--paginate','--slurp',"repos/$env:GITHUB_REPOSITORY/releases?per_page=100")
$matchesForTag = @(foreach ($page in (ConvertFrom-Json ($all -join [Environment]::NewLine))) {
    foreach ($release in $page) { if ($release.tag_name -ceq $tag) { $release } }
})
if ($matchesForTag.Count -gt 1) { throw 'Ambiguous release tag' }
if ($matchesForTag.Count) {
    if ($matchesForTag[0].draft -ne $true) { throw 'Refusing to modify a published release' }
    $known = @($files | ForEach-Object { [IO.Path]::GetFileName($_) })
    foreach ($asset in $matchesForTag[0].assets) {
        if ($known -cnotcontains $asset.name) { throw "Unmanaged draft asset: $($asset.name)" }
    }
    Invoke-GitHub @('release','edit',$tag,'--draft','--target',$env:GITHUB_SHA,'--title',$title,'--notes-file',$body)
    Invoke-GitHub (@('release','upload',$tag,'--clobber') + $files)
} else {
    Invoke-GitHub (@('release','create',$tag,'--draft','--target',$env:GITHUB_SHA,'--title',$title,'--notes-file',$body) + $files)
}
$info = Invoke-GitHub @('release','view',$tag,'--json','isDraft,assets,tagName,url,targetCommitish,body')
$published = ConvertFrom-Json ($info -join [Environment]::NewLine)
if ($published.isDraft -ne $true -or $published.tagName -cne $tag -or $published.assets.Count -ne 4) {
    throw 'Expected a draft with four attachments'
}
if ($published.targetCommitish -cne $env:GITHUB_SHA -or !$published.body.Contains($env:GITHUB_SHA) -or
    !$published.body.Contains($run) -or $published.body.Contains('@@')) {
    throw 'Draft commit or verification notes do not match the build'
}
$verify = Join-Path $env:RUNNER_TEMP ('verify-' + [Guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($verify)
Invoke-GitHub @('release','download',$tag,'--dir',$verify)
foreach ($file in $files) {
    $name = [IO.Path]::GetFileName($file)
    if ((Get-FileHash -LiteralPath "$verify\$name").Hash -cne (Get-FileHash -LiteralPath $file).Hash) {
        throw "Draft attachment failed verification: $name"
    }
}
Write-Host "Verified draft and four attachments at $($published.url)"
if ($env:GITHUB_STEP_SUMMARY) {
    $line = "Verified the [$tag draft]($($published.url)) and all four attachments for $env:GITHUB_SHA."
    [IO.File]::AppendAllText($env:GITHUB_STEP_SUMMARY,$line,[Text.UTF8Encoding]::new($false))
}
