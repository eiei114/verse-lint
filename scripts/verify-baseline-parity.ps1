# Exact-base-versus-HEAD output parity sweep.
#
# The pre-slice baseline is the merge base of HEAD and the base branch
# (`-BaseBranch`, default `origin/main`), i.e. the commit this slice branched
# from. The sweep builds a binary from that commit and one from HEAD, then
# compares them over the self-authored fixtures in text, JSON and SARIF.
#
# The merge base is used rather than `HEAD^` on purpose: a stacked or amended
# PR would make `HEAD^` an already-sliced commit and the comparison would pass
# trivially. When the base branch is missing locally the commit stated in
# `-BaseRef` is required, so the gate fails instead of silently weakening.
#
# Every comparison is byte-exact on stdout, stderr and the process exit code.
# Any mismatch fails the script, and `scripts/verify.ps1` runs the script, so a
# regression cannot reach a green Windows verification path.
#
# Two narrow exceptions exist because neither is a regression.
#
# The first is registry-derived SARIF metadata: `runs[].tool.driver.rules` is
# derived from the live registry. A slice that registers a rule gains one driver
# entry in every SARIF document, and a slice
# that makes a registered rule fixable changes that rule's `properties.fixable`
# and the closing sentence of its `help.text`. A SARIF case is therefore accepted
# when one of those two registry-derived changes is the whole difference and
# nothing else: with the registry-derived rule list removed from both documents
# every field must still be identical, every rule the baseline emitted must
# appear byte-for-byte unchanged apart from an accepted `fixable` flip, and at
# least one such addition or flip must explain the difference. A flipped rule
# only changes `false` -> `true`, its `help.text` must be the baseline sentence
# for a fixable rule, and every other field of that entry stays identical. Any
# other change to an existing rule, a changed result, region, artifact,
# invocation or count, a different exit code or any stderr difference still
# fails, and every text and JSON comparison stays byte-exact apart from the
# documented additive field below. The acceptance is
# recorded per case in the report as `sarifDriverRuleAdded` and
# `sarifFixableFlagChanges`.
#
# The second exception is the documented additive JSON field `suppressedBy`:
# every diagnostic gains it, `null` on an active finding and the removing
# directive's `mode` plus `#` `position` on a suppressed one. It is additive by
# design — `schemaVersion` stays 1 and no other field's meaning moves — so a
# JSON case is accepted when the field is the whole difference: the field is
# absent from every baseline diagnostic, present on every HEAD diagnostic, its
# removed value is well formed for that diagnostic's own `suppressed` boolean,
# and the rest of the document is byte-identical once the field is removed. The
# renderer emits the field as the last member of every diagnostic object, so the
# member is removed from HEAD's raw JSON text together with the comma in front
# of it and the remaining text is compared against the baseline text byte for
# byte — a formatting, escape or case difference anywhere else still fails. A
# document where no diagnostic gained the field, a suppressed finding without a
# directive, an active finding with one, an unknown mode, a mode that is not a
# string or an extra property inside the directive all still fail, and every
# text and SARIF comparison stays byte-exact. The acceptance is recorded per case
# in the report as
# `jsonSuppressedByAddition` and `suppressedByFields`.
#
# Local artifact: the JSON report under `target/verification/baseline-parity/`
# is not committed.
param(
    [string]$BaseBranch = 'origin/main',
    [string]$BaseRef = '',
    [string]$Profile = 'release',
    [string]$FixtureDir = "$PSScriptRoot/../tests/fixtures/baseline",
    [string]$ReportDir = "$PSScriptRoot/../target/verification/baseline-parity",
    [string]$ToolchainBin = '',
    [string]$BaselineBinary = '',
    [switch]$SelfTest
)
$ErrorActionPreference = 'Stop'

# The two closing sentences `src/sarif.rs` derives from a rule's `fixable` flag,
# and the only driver-rule fields a registry flip may therefore change.
$script:NoFixHelp = 'No automatic fix.'
$script:FixableHelp = 'The CLI can apply this safe fix after validation; this SARIF contains no edit suggestions.'

# One driver-rule entry exactly as the SARIF renderer emits it, so the flip
# decision can be exercised on documents that were never built.
function New-DriverRule {
    param(
        [bool]$Fixable,
        [string]$Level = 'warning',
        [string]$Name = 'ExcessFinalBlankLines',
        [string]$ShortDescription = 'File ends with excess blank lines',
        [string[]]$Tags = @('style')
    )
    $sentence = if ($Fixable) { $script:FixableHelp } else { $script:NoFixHelp }
    return [pscustomobject]@{
        id                   = 'V1005'
        name                 = $Name
        shortDescription     = [pscustomobject]@{ text = $ShortDescription }
        help                 = [pscustomobject]@{ text = "$ShortDescription; see docs/rules/v1005.md. $sentence" }
        defaultConfiguration = [pscustomobject]@{ level = $Level; enabled = $false }
        properties           = [pscustomobject]@{ tags = @($Tags); fixable = $Fixable }
    }
}

# A slice may flip a registered rule to fixable. That boolean reaches SARIF in
# exactly two places: `properties.fixable` and the closing sentence of
# `help.text`. A changed existing driver rule is accepted only when those two are
# the whole difference and the flag went false -> true, so id, name, description,
# level, enabled and tags still have to match byte for byte.
function Test-RegistryFixableFlip {
    param([object]$Before, [object]$After)
    if ($Before.properties.fixable -ne $false -or $After.properties.fixable -ne $true) { return $false }
    $help = "$($Before.help.text)"
    if (-not $help.EndsWith($script:NoFixHelp)) { return $false }
    $expected = $help.Substring(0, $help.Length - $script:NoFixHelp.Length) + $script:FixableHelp
    if ("$($After.help.text)" -ne $expected) { return $false }
    # Blank the two permitted fields, then require everything else to be equal.
    $beforeRest = $Before | ConvertTo-Json -Depth 100 -Compress | ConvertFrom-Json
    $afterRest = $After | ConvertTo-Json -Depth 100 -Compress | ConvertFrom-Json
    $beforeRest.help.text = ''
    $afterRest.help.text = ''
    $beforeRest.properties.fixable = $false
    $afterRest.properties.fixable = $false
    return (($beforeRest | ConvertTo-Json -Depth 100 -Compress) -eq ($afterRest | ConvertTo-Json -Depth 100 -Compress))
}

# The accept/reject decision for one comparison, isolated so its truth table can
# be checked without building two binaries. Both exceptions relax the stdout
# comparison only: the exit code and stderr must match in every case.
function Test-ComparisonAccepted {
    param([bool]$SameExit, [bool]$SameOut, [bool]$SameErr, [bool]$SarifStdoutAccepted, [bool]$JsonStdoutAccepted)
    return ($SameExit -and ($SameOut -or $SarifStdoutAccepted -or $JsonStdoutAccepted) -and $SameErr)
}

# One diagnostic object as the JSON renderer emits it, so the suppressedBy rows
# below describe documents that were never produced by a binary.
function New-Diagnostic {
    param(
        [bool]$Suppressed = $false,
        [string]$Mode = 'disable-next-line',
        [object]$Position = [pscustomobject]@{ byteOffset = 9; line = 2; column = 1 }
    )
    $diagnostic = [ordered]@{
        path = 'a.verse'; ruleId = 'V1001'; severity = 'error'; message = 'Trailing whitespace'
        range = [ordered]@{
            start = [ordered]@{ byteOffset = 10; line = 3; column = 11 }
            end = [ordered]@{ byteOffset = 12; line = 3; column = 13 }
        }
        fixable = $true; suppressed = $Suppressed
    }
    $diagnostic.suppressedBy = if ($Suppressed) { [ordered]@{ mode = $Mode; position = $Position } } else { $null }
    return $diagnostic | ConvertTo-Json -Depth 100 -Compress
}

# The end offset (exclusive) of the JSON value that starts at `$Start`: a string,
# a balanced object or array, or a token such as `null`. The suppression exception
# only ever sees `null` and the directive object, so an unexpected value shape is
# still scanned to its real end instead of assumed.
function Find-JsonValueEnd {
    param([string]$Text, [int]$Start)
    if ($Start -ge $Text.Length) { return $Start }
    $first = $Text[$Start]
    if ($first -eq [char]'{' -or $first -eq [char]'[') {
        $depth = 0
        $cursor = $Start
        while ($cursor -lt $Text.Length) {
            $char = $Text[$cursor]
            if ($char -eq [char]'"') {
                $cursor++
                while ($cursor -lt $Text.Length) {
                    if ($Text[$cursor] -eq [char]'\') { $cursor += 2; continue }
                    if ($Text[$cursor] -eq [char]'"') { $cursor++; break }
                    $cursor++
                }
                continue
            }
            if ($char -eq [char]'{' -or $char -eq [char]'[') {
                $depth++
            } elseif ($char -eq [char]'}' -or $char -eq [char]']') {
                $depth--
                if ($depth -eq 0) { return $cursor + 1 }
            }
            $cursor++
        }
        return $cursor
    }
    if ($first -eq [char]'"') {
        $cursor = $Start + 1
        while ($cursor -lt $Text.Length) {
            if ($Text[$cursor] -eq [char]'\') { $cursor += 2; continue }
            if ($Text[$cursor] -eq [char]'"') { return $cursor + 1 }
            $cursor++
        }
        return $cursor
    }
    $cursor = $Start
    while ($cursor -lt $Text.Length -and $Text[$cursor] -notin ',', '}', ']' -and -not [char]::IsWhiteSpace($Text[$cursor])) { $cursor++ }
    return $cursor
}

# Removes every `"suppressedBy"` member from a JSON document and returns the text
# that remains, so the rest of the comparison stays byte-exact. The renderer emits
# the field last in each diagnostic object, so the comma in front of the member is
# removed with it and no neighbouring member keeps a stray comma. Sets
# `$script:suppressedByRemovals` to the number of members removed and returns
# `$null` when the member is not last, which this exception cannot accept.
function Remove-SuppressedByMembers {
    param([string]$Text)
    $script:suppressedByRemovals = 0
    $pieces = [Text.StringBuilder]::new()
    $cursor = 0
    $index = 0
    while ($index -lt $Text.Length) {
        if ($Text[$index] -ne [char]'"') { $index++; continue }
        $start = $index
        $index++
        while ($index -lt $Text.Length) {
            if ($Text[$index] -eq [char]'\') { $index += 2; continue }
            if ($Text[$index] -eq [char]'"') { $index++; break }
            $index++
        }
        if (($index - $start) -lt 2) { continue }
        if ($Text.Substring($start + 1, $index - $start - 2) -cne 'suppressedBy') { continue }
        $afterName = $index
        while ($afterName -lt $Text.Length -and [char]::IsWhiteSpace($Text[$afterName])) { $afterName++ }
        if ($afterName -ge $Text.Length -or $Text[$afterName] -ne [char]':') { continue }
        $afterName++
        while ($afterName -lt $Text.Length -and [char]::IsWhiteSpace($Text[$afterName])) { $afterName++ }
        $valueEnd = Find-JsonValueEnd -Text $Text -Start $afterName
        $comma = $start - 1
        while ($comma -ge 0 -and [char]::IsWhiteSpace($Text[$comma])) { $comma-- }
        if ($comma -lt 0 -or $Text[$comma] -ne [char]',') { return $null }
        [void]$pieces.Append($Text.Substring($cursor, $comma - $cursor))
        $cursor = $valueEnd
        $index = $valueEnd
        $script:suppressedByRemovals++
    }
    [void]$pieces.Append($Text.Substring($cursor))
    return $pieces.ToString()
}

# The one additive JSON change this sweep accepts: every diagnostic gains
# `suppressedBy`, `null` on an active finding and the removing directive's `mode`
# and `#` `position` on a suppressed one. The field's member is removed from HEAD's
# text, its value is checked against that diagnostic's own `suppressed` boolean,
# and the remaining text must then equal the baseline document byte for byte. Field
# names are compared case-sensitively. Anything else — a field added somewhere
# else, a changed value, a changed spelling of any other value, a directive on an
# active finding, no directive on a suppressed one, an unknown or non-string mode,
# an extra property or a non-integer position — is a mismatch. Returns $true only
# in the accepted case and leaves the reason in `$script:suppressedByFailure`.
function Test-SuppressedByAddition {
    param([byte[]]$BeforeBytes, [byte[]]$AfterBytes)
    $script:suppressedByFailure = $null
    $script:suppressedByFields = 0
    $script:suppressedByRemovals = 0
    try {
        $before = [Text.Encoding]::UTF8.GetString($BeforeBytes) | ConvertFrom-Json -Depth 100
        $after = [Text.Encoding]::UTF8.GetString($AfterBytes) | ConvertFrom-Json -Depth 100
    } catch {
        $script:suppressedByFailure = "not parseable JSON: $_"
        return $false
    }
    $beforeDiagnostics = @($before.diagnostics)
    $afterDiagnostics = @($after.diagnostics)
    if ($beforeDiagnostics.Count -ne $afterDiagnostics.Count) {
        $script:suppressedByFailure = "diagnostic count changed ($($beforeDiagnostics.Count) -> $($afterDiagnostics.Count))"
        return $false
    }
    $added = 0
    for ($index = 0; $index -lt $afterDiagnostics.Count; $index++) {
        $addedDiagnostic = $afterDiagnostics[$index]
        $baselineDiagnostic = $beforeDiagnostics[$index]
        # Property names are matched case-sensitively, so `SuppressedBy` is a
        # different member and cannot stand in for the documented field.
        $baselineFields = @($baselineDiagnostic.PSObject.Properties | Where-Object { $_.Name -ceq 'suppressedBy' })
        if ($baselineFields.Count -gt 0) {
            $script:suppressedByFailure = 'the baseline document already carries suppressedBy, so the difference is not this addition'
            return $false
        }
        $headFields = @($addedDiagnostic.PSObject.Properties | Where-Object { $_.Name -ceq 'suppressedBy' })
        if ($headFields.Count -ne 1) {
            $script:suppressedByFailure = 'a diagnostic did not gain suppressedBy'
            return $false
        }
        $value = $headFields[0].Value
        if ("$($addedDiagnostic.suppressed)" -eq 'true') {
            if ($null -eq $value) {
                $script:suppressedByFailure = 'a suppressed finding carries no directive'
                return $false
            }
            if ($value -isnot [pscustomobject]) {
                $script:suppressedByFailure = 'the directive is not an object'
                return $false
            }
            $names = @($value.PSObject.Properties.Name | Sort-Object)
            if (($names -join ',') -cne 'mode,position') {
                $script:suppressedByFailure = "the directive carries fields beyond mode and position ($($names -join ', '))"
                return $false
            }
            # A singleton array interpolates to the mode name, so the type is
            # checked before the enum rather than trusting the string form.
            if ($value.mode -isnot [string]) {
                $script:suppressedByFailure = 'the directive mode is not a string'
                return $false
            }
            if ("$($value.mode)" -cnotin @('disable-line', 'disable-next-line')) {
                $script:suppressedByFailure = "unknown directive mode '$($value.mode)'"
                return $false
            }
            if ($null -eq $value.position) {
                $script:suppressedByFailure = 'the directive has no position'
                return $false
            }
            $positionNames = @($value.position.PSObject.Properties.Name | Sort-Object)
            if (($positionNames -join ',') -cne 'byteOffset,column,line') {
                $script:suppressedByFailure = "the directive position carries fields beyond byteOffset, line and column ($($positionNames -join ', '))"
                return $false
            }
            foreach ($field in @(@{ Name = 'byteOffset'; Minimum = 0 }, @{ Name = 'line'; Minimum = 1 }, @{ Name = 'column'; Minimum = 1 })) {
                $number = $value.position.($field.Name)
                if (-not (($number -is [int]) -or ($number -is [long])) -or $number -lt $field.Minimum) {
                    $script:suppressedByFailure = "the directive position $($field.Name) is not an integer >= $($field.Minimum)"
                    return $false
                }
            }
        } elseif ($null -ne $value) {
            $script:suppressedByFailure = 'an active finding carries a directive'
            return $false
        }
        $added++
    }
    if ($added -lt 1) {
        $script:suppressedByFailure = 'no diagnostic gained suppressedBy, so the difference is unexplained'
        return $false
    }
    # The remaining documents must agree once the accepted field is removed, so
    # the members are stripped from HEAD's raw text and what is left is compared
    # against the baseline text byte for byte — parsing and re-serializing would
    # also hide a whitespace, escape or case difference elsewhere in the document.
    $beforeText = [Text.Encoding]::UTF8.GetString($BeforeBytes)
    $afterText = [Text.Encoding]::UTF8.GetString($AfterBytes)
    $stripped = Remove-SuppressedByMembers $afterText
    if ($null -eq $stripped) {
        $script:suppressedByFailure = 'the directive is not the last member of the diagnostic, so the addition cannot be removed cleanly'
        return $false
    }
    if ($script:suppressedByRemovals -ne $added) {
        $script:suppressedByFailure = "the document carries suppressedBy in $($script:suppressedByRemovals) place(s) but $added diagnostic(s) gained it"
        return $false
    }
    if ($beforeText -cne $stripped) {
        $script:suppressedByFailure = 'a field other than suppressedBy differs; the remaining documents are not byte-identical'
        return $false
    }
    $script:suppressedByFields = $added
    return $true
}

if ($SelfTest) {
    # Each row is a comparison the sweep must judge. The two `$true` SarifOnly
    # rows with a differing exit code or stderr are the defect this check
    # exists for: an earlier version skipped the failure check entirely when the
    # SARIF stdout exception applied, so a changed exit code or stderr passed.
    $rows = @(
        @{ Name = 'all equal'; Exit = $true; Out = $true; Err = $true; Sarif = $false; Json = $false; Accept = $true },
        @{ Name = 'stdout differs, no exception'; Exit = $true; Out = $false; Err = $true; Sarif = $false; Json = $false; Accept = $false },
        @{ Name = 'stdout differs, driver rule added'; Exit = $true; Out = $false; Err = $true; Sarif = $true; Json = $false; Accept = $true },
        @{ Name = 'exit differs'; Exit = $false; Out = $true; Err = $true; Sarif = $false; Json = $false; Accept = $false },
        @{ Name = 'exit differs, driver rule added'; Exit = $false; Out = $false; Err = $true; Sarif = $true; Json = $false; Accept = $false },
        @{ Name = 'stderr differs'; Exit = $true; Out = $true; Err = $false; Sarif = $false; Json = $false; Accept = $false },
        @{ Name = 'stderr differs, driver rule added'; Exit = $true; Out = $false; Err = $false; Sarif = $true; Json = $false; Accept = $false },
        @{ Name = 'exit and stderr differ, driver rule added'; Exit = $false; Out = $false; Err = $false; Sarif = $true; Json = $false; Accept = $false },
        @{ Name = 'stdout differs, suppressedBy added'; Exit = $true; Out = $false; Err = $true; Sarif = $false; Json = $true; Accept = $true },
        @{ Name = 'exit differs, suppressedBy added'; Exit = $false; Out = $false; Err = $true; Sarif = $false; Json = $true; Accept = $false },
        @{ Name = 'stderr differs, suppressedBy added'; Exit = $true; Out = $false; Err = $false; Sarif = $false; Json = $true; Accept = $false }
    )
    foreach ($row in $rows) {
        $actual = Test-ComparisonAccepted -SameExit $row.Exit -SameOut $row.Out -SameErr $row.Err -SarifStdoutAccepted $row.Sarif -JsonStdoutAccepted $row.Json
        if ($actual -ne $row.Accept) {
            throw "Comparison decision self-check failed for '$($row.Name)': expected accepted=$($row.Accept), got $actual"
        }
    }
    Write-Output "Comparison decision self-check passed ($($rows.Count) rows): each exception relaxes stdout only, never the exit code or stderr."

    # Rows for the registry fixable flip. Each row is a pair of driver-rule
    # entries; only the first may be accepted, and every other row shows that a
    # neighbouring field still fails the gate.
    $flipRows = @(
        @{ Name = 'a fixable flip with its own help sentence'; Before = (New-DriverRule -Fixable $false); After = (New-DriverRule -Fixable $true); Accept = $true },
        @{ Name = 'unchanged rule'; Before = (New-DriverRule -Fixable $false); After = (New-DriverRule -Fixable $false); Accept = $false },
        @{ Name = 'fixable removed'; Before = (New-DriverRule -Fixable $true); After = (New-DriverRule -Fixable $false); Accept = $false },
        @{ Name = 'flip with a stale help sentence'; Before = (New-DriverRule -Fixable $false); After = (New-DriverRule -Fixable $false); Accept = $false },
        @{ Name = 'flip with a changed level'; Before = (New-DriverRule -Fixable $false); After = (New-DriverRule -Fixable $true -Level 'error'); Accept = $false },
        @{ Name = 'flip with a changed name'; Before = (New-DriverRule -Fixable $false); After = (New-DriverRule -Fixable $true -Name 'Renamed'); Accept = $false },
        @{ Name = 'flip with a changed description'; Before = (New-DriverRule -Fixable $false); After = (New-DriverRule -Fixable $true -ShortDescription 'Another message'); Accept = $false },
        @{ Name = 'flip with a changed tag'; Before = (New-DriverRule -Fixable $false); After = (New-DriverRule -Fixable $true -Tags @('style', 'extra')); Accept = $false }
    )
    # The stale-sentence row: the flag moves but the renderer's help text did not.
    $staleAfter = New-DriverRule -Fixable $true
    $staleAfter.help.text = (New-DriverRule -Fixable $false).help.text
    $flipRows[3].After = $staleAfter
    foreach ($row in $flipRows) {
        $actual = Test-RegistryFixableFlip -Before $row.Before -After $row.After
        if ($actual -ne $row.Accept) {
            throw "Registry flip self-check failed for '$($row.Name)': expected accepted=$($row.Accept), got $actual"
        }
    }
    Write-Output "Registry flip self-check passed ($($flipRows.Count) rows): only a false -> true fixable flip with its own help sentence is accepted."

    # Rows for the additive JSON field. Each row is a baseline document and a
    # HEAD document; only the first may be accepted, and every other row shows
    # that a neighbouring defect still fails the gate.
    $envelope = '{"schemaVersion":1,"tool":{"name":"verse-lint","version":"0.1.0"},"diagnostics":[@DIAGNOSTICS@],"executionErrors":[],"summary":{"filesChecked":1,"filesChanged":0,"errors":1,"warnings":0,"suppressed":0,"complete":true}}'
    function New-Envelope([string]$Diagnostics) { return $envelope.Replace('@DIAGNOSTICS@', $Diagnostics) }
    function New-DiagnosticWithoutDirective([bool]$Suppressed = $false) {
        $diagnostic = New-Diagnostic -Suppressed $Suppressed | ConvertFrom-Json
        $diagnostic.PSObject.Properties.Remove('suppressedBy')
        return $diagnostic | ConvertTo-Json -Depth 100 -Compress
    }
    $jsonRows = @(
        @{
            Name = 'one suppressed diagnostic gains its directive'
            Before = (New-Envelope (New-DiagnosticWithoutDirective $true)); After = (New-Envelope (New-Diagnostic $true)); Accept = $true
        },
        @{
            Name = 'an active diagnostic gains a null directive'
            Before = (New-Envelope (New-DiagnosticWithoutDirective $false)); After = (New-Envelope (New-Diagnostic $false)); Accept = $true
        },
        @{
            Name = 'the directive is added but another field changed too'
            Before = (New-Envelope (New-DiagnosticWithoutDirective $true));
            After = ((New-Envelope (New-Diagnostic $true)).Replace('"errors":1', '"errors":2')); Accept = $false
        },
        @{
            Name = 'a suppressed diagnostic keeps a null directive'
            Before = (New-Envelope (New-DiagnosticWithoutDirective $true)); After = (New-Envelope (New-Diagnostic $false)); Accept = $false
        },
        @{
            Name = 'an active diagnostic gains a directive'
            Before = (New-Envelope (New-DiagnosticWithoutDirective $false)); After = (New-Envelope (New-Diagnostic $true)); Accept = $false
        },
        @{
            Name = 'an unknown directive mode'
            Before = (New-Envelope (New-DiagnosticWithoutDirective $true)); After = (New-Envelope (New-Diagnostic $true -Mode 'disable-forever')); Accept = $false
        },
        @{
            Name = 'an extra property inside the directive'
            Before = (New-Envelope (New-DiagnosticWithoutDirective $true));
            After = (New-Envelope (New-Diagnostic $true -Position ([pscustomobject]@{ byteOffset = 9; line = 2; column = 1; extra = 1 }))); Accept = $false
        },
        @{
            Name = 'a non-integer directive position'
            Before = (New-Envelope (New-DiagnosticWithoutDirective $true));
            After = (New-Envelope (New-Diagnostic $true -Position ([pscustomobject]@{ byteOffset = 9.5; line = 2; column = 1 }))); Accept = $false
        },
        @{
            Name = 'the baseline already carries the directive'
            Before = (New-Envelope (New-Diagnostic $true)); After = (New-Envelope (New-Diagnostic $true)); Accept = $false
        },
        @{
            Name = 'the directive is added but the rest of the document is reformatted'
            Before = (New-Envelope (New-DiagnosticWithoutDirective $true));
            After = ((New-Envelope (New-Diagnostic $true)).Replace('"filesChanged":0', '"filesChanged": 0')); Accept = $false
        },
        @{
            Name = 'the directive is added but another value changes case'
            Before = (New-Envelope (New-DiagnosticWithoutDirective $true));
            After = ((New-Envelope (New-Diagnostic $true)).Replace('Trailing whitespace', 'TRAILING WHITESPACE')); Accept = $false
        },
        @{
            Name = 'the directive is added but another string changes its escape spelling'
            Before = (New-Envelope (New-DiagnosticWithoutDirective $true));
            After = ((New-Envelope (New-Diagnostic $true)).Replace('"path":"a.verse"', '"path":"\u0061.verse"')); Accept = $false
        },
        @{
            Name = 'the directive is added under a wrongly cased member name'
            Before = (New-Envelope (New-DiagnosticWithoutDirective $true));
            After = ((New-Envelope (New-Diagnostic $true)).Replace('"suppressedBy"', '"SuppressedBy"')); Accept = $false
        },
        @{
            Name = 'a singleton array as the directive mode'
            Before = (New-Envelope (New-DiagnosticWithoutDirective $true));
            After = ((New-Envelope (New-Diagnostic $true)).Replace('"mode":"disable-next-line"', '"mode":["disable-line"]')); Accept = $false
        },
        @{
            Name = 'a wrongly cased mode member inside the directive'
            Before = (New-Envelope (New-DiagnosticWithoutDirective $true));
            After = ((New-Envelope (New-Diagnostic $true)).Replace('"mode":"disable-next-line"', '"Mode":"disable-next-line"')); Accept = $false
        }
    )
    foreach ($row in $jsonRows) {
        $bytes = [Text.Encoding]::UTF8.GetBytes($row.Before)
        $headBytes = [Text.Encoding]::UTF8.GetBytes($row.After)
        $actual = Test-SuppressedByAddition $bytes $headBytes
        if ($actual -ne $row.Accept) {
            throw "suppressedBy self-check failed for '$($row.Name)': expected accepted=$($row.Accept), got $actual ($($script:suppressedByFailure))"
        }
    }
    Write-Output "suppressedBy self-check passed ($($jsonRows.Count) rows): only a well-formed additive directive on every diagnostic is accepted and the remaining text stays byte-identical."
    exit 0
}
if ($Profile -notin @('release', 'dev')) { throw "Unsupported profile '$Profile'; use release or dev" }
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$FixtureDir = (Resolve-Path $FixtureDir).Path
$ReportDir = [IO.Path]::GetFullPath($ReportDir)
Push-Location $repo
$worktree = $null
$savedPath = $env:Path
$savedToolchain = $env:RUSTUP_TOOLCHAIN
$savedTargetDir = $env:CARGO_TARGET_DIR
$savedRustc = $env:RUSTC
$savedRustdoc = $env:RUSTDOC
# The sweep compares two builds of this repository, so it must control where
# they land. An inherited CARGO_TARGET_DIR would put HEAD's binary somewhere
# else and the "HEAD binary not found" check would abort the gate.
$env:CARGO_TARGET_DIR = $null
try {
    # Resolve the pinned toolchain without trusting PATH ordering (mise installs
    # may precede the rustup proxies).
    if (-not $ToolchainBin) {
        $match = Select-String -Path rust-toolchain.toml -Pattern '^channel\s*=\s*"([^"]+)"'
        if (-not $match) { throw 'No pinned Rust channel found' }
        $channel = $match.Matches[0].Groups[1].Value
        $rustc = (rustup which --toolchain $channel rustc)
        if ($LASTEXITCODE -ne 0) { throw "Cannot resolve the pinned compiler ($channel)" }
        $ToolchainBin = Split-Path -Parent $rustc.Trim()
        $env:RUSTUP_TOOLCHAIN = $channel
    }
    $env:Path = $ToolchainBin + [IO.Path]::PathSeparator + $savedPath
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { throw 'cargo is unavailable' }

    function Resolve-Commit([string]$ref) {
        if (-not $ref) { return $null }
        $sha = (git rev-parse --verify --quiet "$ref^{commit}" 2>$null)
        if ($LASTEXITCODE -ne 0 -or -not $sha) { return $null }
        return "$sha".Trim()
    }

    if ($BaseRef) {
        # An explicit baseline is authoritative; it must be a real commit.
        $baseSha = Resolve-Commit $BaseRef
        if (-not $baseSha) { throw "-BaseRef '$BaseRef' is not a commit in this checkout" }
    } else {
        # `origin/main` may be absent in a local checkout that never fetched it.
        # Trying `main` keeps the local run usable; CI always has the remote ref.
        $branchSha = Resolve-Commit $BaseBranch
        if (-not $branchSha -and $BaseBranch -eq 'origin/main') { $branchSha = Resolve-Commit 'main' }
        if (-not $branchSha) {
            throw "Cannot resolve the base branch '$BaseBranch'. Fetch base history (ci.yml checks out full history) or pass -BaseRef <pre-slice commit>"
        }
        $baseSha = "$(git merge-base HEAD $branchSha)".Trim()
        if ($LASTEXITCODE -ne 0 -or -not $baseSha) {
            throw "No merge base between HEAD and '$BaseBranch'; pass -BaseRef <pre-slice commit>"
        }
        if ($baseSha -eq (git rev-parse HEAD).Trim()) {
            # HEAD is already on the base branch: a post-merge push to main, where
            # the merge base is HEAD itself and there is nothing to diff against.
            # The commit that just landed has HEAD^ as its parent on main, so
            # that is the pre-slice state. This self-updates with history instead
            # of pinning a hash that would drift into a false failure.
            $baseSha = Resolve-Commit 'HEAD^'
            if (-not $baseSha) { throw 'HEAD is on the base branch and has no parent to compare against' }
        }
    }
    $headSha = (git rev-parse --verify HEAD).Trim()
    if ($baseSha -eq $headSha) { throw "Baseline resolves to HEAD ($headSha); there is nothing to compare" }
    if (git status --porcelain) {
        throw 'The parity sweep needs a clean working tree so HEAD names the exact tested bytes'
    }

    $targetTriple = 'x86_64-pc-windows-msvc'
    $exeName = 'verse-lint.exe'
    $profileDir = if ($Profile -eq 'dev') { 'debug' } else { 'release' }
    $headExe = Join-Path $repo "target/$targetTriple/$profileDir/$exeName"
    $baselineCache = Join-Path $repo "target/verification/baseline/$($baseSha.Substring(0, 12))/$profileDir"
    $baselineExe = if ($BaselineBinary) { (Resolve-Path $BaselineBinary).Path } else { Join-Path $baselineCache $exeName }

    Write-Output "Baseline commit: $baseSha"
    Write-Output "HEAD commit:     $headSha"

    # Build HEAD from the checkout under test.
    & cargo build --locked "--profile=$Profile" --target $targetTriple
    if ($LASTEXITCODE -ne 0) { throw 'HEAD build failed' }
    if (-not (Test-Path $headExe)) { throw "HEAD binary not found at $headExe" }

    # Build the baseline from that commit only. The binary is cached per base
    # SHA and profile so repeated local runs do not rebuild it.
    if (-not (Test-Path $baselineExe)) {
        $worktree = Join-Path ([IO.Path]::GetTempPath()) ("verse-lint-baseline-" + [Guid]::NewGuid())
        & git worktree add --detach --quiet $worktree $baseSha
        if ($LASTEXITCODE -ne 0) { throw "Cannot create the baseline worktree at $baseSha" }
        Push-Location $worktree
        try {
            & cargo build --locked "--profile=$Profile" --target $targetTriple
            if ($LASTEXITCODE -ne 0) { throw 'Baseline build failed' }
            $built = Join-Path $worktree "target/$targetTriple/$profileDir/$exeName"
            if (-not (Test-Path $built)) { throw "Baseline binary not found at $built" }
            New-Item -ItemType Directory -Force -Path $baselineCache | Out-Null
            Copy-Item $built $baselineExe -Force
        } finally {
            Pop-Location
        }
    }
    Write-Output "HEAD binary:     $headExe"
    Write-Output "Baseline binary: $baselineExe"

    # Byte-exact capture: raw stdout/stderr bytes, exit code and a deadline.
    function Invoke-Captured {
        param([string]$Exe, [string]$WorkingDirectory, [string[]]$Arguments, [string]$InputText, [int]$TimeoutMs)
        $start = [Diagnostics.ProcessStartInfo]::new($Exe)
        $start.WorkingDirectory = $WorkingDirectory
        $start.UseShellExecute = $false
        $start.RedirectStandardOutput = $true
        $start.RedirectStandardError = $true
        $start.RedirectStandardInput = $PSBoundParameters.ContainsKey('InputText')
        foreach ($argument in $Arguments) { $start.ArgumentList.Add($argument) }
        $process = [Diagnostics.Process]::Start($start)
        try {
            if ($start.RedirectStandardInput) {
                $process.StandardInput.Write($InputText)
                $process.StandardInput.Close()
            }
            $out = [IO.MemoryStream]::new()
            $err = [IO.MemoryStream]::new()
            $stdoutTask = $process.StandardOutput.BaseStream.CopyToAsync($out)
            $stderrTask = $process.StandardError.BaseStream.CopyToAsync($err)
            if (-not $process.WaitForExit($TimeoutMs)) {
                $process.Kill($true)
                throw "Timed out after ${TimeoutMs}ms: $Exe $($Arguments -join ' ')"
            }
            [void]$stdoutTask.GetAwaiter().GetResult()
            [void]$stderrTask.GetAwaiter().GetResult()
            return [pscustomobject]@{
                ExitCode = $process.ExitCode
                Stdout   = $out.ToArray()
                Stderr   = $err.ToArray()
            }
        } finally {
            $process.Dispose()
        }
    }

    function Get-HexDigest {
        param([byte[]]$Bytes)
        $sha = [Security.Cryptography.SHA256]::Create()
        try { return ([BitConverter]::ToString($sha.ComputeHash($Bytes))).Replace('-', '').ToLowerInvariant() }
        finally { $sha.Dispose() }
    }

    $fixtures = @(Get-ChildItem -LiteralPath $FixtureDir -Filter '*.verse' -File | Sort-Object Name)
    if ($fixtures.Count -lt 10) { throw "Fixture corpus is unexpectedly small ($($fixtures.Count) files)" }
    $allRules = '--select=V1001,V1002,V1003,V2001,V2002'
    $selections = @(
        @{ Name = 'default-selection'; Extra = @() },
        @{ Name = 'all-rules'; Extra = @($allRules) }
    )
    $formats = @('text', 'json', 'sarif')
    # A bounded stdin subset: stdin reaches the same rules through a different
    # input path, so parity is asserted there too.
    $stdinFixtures = @('clean.verse', 'trailing-whitespace.verse', 'suppressed.verse', 'refuse-unterminated-comment.verse')

    $comparisons = [Collections.Generic.List[object]]::new()
    $failures = [Collections.Generic.List[string]]::new()

    # Whole-document SARIF equivalence except `runs[].tool.driver.rules`, which
    # is registry-derived and therefore legitimately grows when a slice registers
    # a rule. Returns $true only when every other field is identical and every
    # baseline driver rule still appears unchanged. The reason for a refusal is
    # left in `$script:driverRuleFailure` so the caller can report it.
    function Test-SarifAddsOnlyDriverRules {
        param([byte[]]$BeforeBytes, [byte[]]$AfterBytes)
        $script:driverRuleFailure = $null
        try {
            $before = [Text.Encoding]::UTF8.GetString($BeforeBytes) | ConvertFrom-Json -Depth 100
            $after = [Text.Encoding]::UTF8.GetString($AfterBytes) | ConvertFrom-Json -Depth 100
        } catch {
            $script:driverRuleFailure = "not parseable SARIF: $_"
            return $false
        }
        $beforeRuns = @($before.runs)
        $afterRuns = @($after.runs)
        if ($beforeRuns.Count -ne $afterRuns.Count) {
            $script:driverRuleFailure = "run count changed ($($beforeRuns.Count) -> $($afterRuns.Count))"
            return $false
        }
        for ($index = 0; $index -lt $beforeRuns.Count; $index++) {
            $beforeRules = @($beforeRuns[$index].tool.driver.rules)
            $afterRules = @($afterRuns[$index].tool.driver.rules)
            # Empty the registry-derived list on both sides, then compare the whole
            # remaining document. Any other difference refuses the comparison.
            $beforeRuns[$index].tool.driver.rules = @()
            $afterRuns[$index].tool.driver.rules = @()
            $beforeRest = $before | ConvertTo-Json -Depth 100 -Compress
            $afterRest = $after | ConvertTo-Json -Depth 100 -Compress
            if ($beforeRest -ne $afterRest) {
                $script:driverRuleFailure = 'a field other than tool.driver.rules differs'
                return $false
            }

            # Every baseline rule has to survive unchanged, apart from a
            # registry `fixable` flip, and an addition or a flip has to explain the
            # difference.
            $script:driverRuleFlagChanges = 0
            $afterById = @{}
            foreach ($rule in $afterRules) {
                $afterById["$($rule.id)"] = $rule
            }
            foreach ($rule in $beforeRules) {
                $id = "$($rule.id)"
                if (-not $afterById.ContainsKey($id)) {
                    $script:driverRuleFailure = "baseline driver rule $id disappeared"
                    return $false
                }
                $afterRule = $afterById[$id]
                if (($afterRule | ConvertTo-Json -Depth 100 -Compress) -ne ($rule | ConvertTo-Json -Depth 100 -Compress)) {
                    if (-not (Test-RegistryFixableFlip -Before $rule -After $afterRule)) {
                        $script:driverRuleFailure = "driver rule $id changed beyond a registry fixable flag"
                        return $false
                    }
                    $script:driverRuleFlagChanges++
                }
            }
            if ($afterRules.Count -le $beforeRules.Count -and $script:driverRuleFlagChanges -eq 0) {
                $script:driverRuleFailure = 'no driver rule was added or flipped to fixable, so the difference is unexplained'
                return $false
            }
        }
        return $true
    }

    function Compare-Case {
        param([string]$Name, [string]$Format, [string[]]$Arguments, [string]$InputText)
        $limit = if ($Name -like 'corpus-*') { 60000 } else { 15000 }
        if ($PSBoundParameters.ContainsKey('InputText')) {
            $before = Invoke-Captured -Exe $baselineExe -WorkingDirectory $FixtureDir -Arguments $Arguments -InputText $InputText -TimeoutMs $limit
            $after = Invoke-Captured -Exe $headExe -WorkingDirectory $FixtureDir -Arguments $Arguments -InputText $InputText -TimeoutMs $limit
        } else {
            $before = Invoke-Captured -Exe $baselineExe -WorkingDirectory $FixtureDir -Arguments $Arguments -TimeoutMs $limit
            $after = Invoke-Captured -Exe $headExe -WorkingDirectory $FixtureDir -Arguments $Arguments -TimeoutMs $limit
        }
        $sameExit = $before.ExitCode -eq $after.ExitCode
        $sameOut = (Get-HexDigest $before.Stdout) -eq (Get-HexDigest $after.Stdout)
        $sameErr = (Get-HexDigest $before.Stderr) -eq (Get-HexDigest $after.Stderr)
        # A SARIF case may differ from the baseline in exactly one documented way:
        # `tool.driver.rules` gains the rule this slice registered, or changes
        # registry-derived metadata for a rule this slice made fixable. The
        # structural check below proves that is the whole difference, so it can
        # stand in for byte equality without weakening any other comparison.
        $sarifOnly = $false
        $flagChanges = 0
        if (-not $sameOut -and $Format -eq 'sarif') {
            $sarifOnly = Test-SarifAddsOnlyDriverRules $before.Stdout $after.Stdout
            if ($sarifOnly) { $flagChanges = $script:driverRuleFlagChanges }
            if (-not $sarifOnly) {
                $reason = $script:driverRuleFailure
                $failures.Add("MISMATCH $Name [$($Arguments -join ' ')]: SARIF differs beyond the registry-derived driver rule list ($reason)")
            }
        }
        # A JSON case may differ from the baseline in exactly one documented way:
        # every diagnostic gains the additive `suppressedBy` field. The structural
        # check below proves that is the whole difference, so it can stand in for
        # byte equality without weakening any other comparison.
        $jsonOnly = $false
        $suppressedByFields = 0
        if (-not $sameOut -and $Format -eq 'json') {
            $jsonOnly = Test-SuppressedByAddition $before.Stdout $after.Stdout
            if ($jsonOnly) { $suppressedByFields = $script:suppressedByFields }
            if (-not $jsonOnly) {
                $reason = $script:suppressedByFailure
                $failures.Add("MISMATCH $Name [$($Arguments -join ' ')]: JSON differs beyond the additive suppressedBy field ($reason)")
            }
        }
        $comparisons.Add([pscustomobject]@{
                case             = $Name
                arguments        = ($Arguments -join ' ')
                exitCode         = $after.ExitCode
                exitCodeSame     = $sameExit
                stdoutSame       = $sameOut
                stderrSame       = $sameErr
                sarifDriverRuleAdded = $sarifOnly
                sarifFixableFlagChanges = $flagChanges
                jsonSuppressedByAddition = $jsonOnly
                suppressedByFields = $suppressedByFields
                stdoutSha256     = (Get-HexDigest $after.Stdout)
                stdoutBytes      = $after.Stdout.Length
            })
        # Both exceptions are about stdout only. A differing exit code or a
        # differing stderr fails every case, so that check cannot be skipped
        # when an exception applies.
        if (-not (Test-ComparisonAccepted -SameExit $sameExit -SameOut $sameOut -SameErr $sameErr -SarifStdoutAccepted $sarifOnly -JsonStdoutAccepted $jsonOnly)) {
            $detail = "MISMATCH $Name [$($Arguments -join ' ')]: exit $($before.ExitCode)->$($after.ExitCode), stdoutSame=$sameOut, stderrSame=$sameErr, driverRuleAdditionAccepted=$sarifOnly, suppressedByAdditionAccepted=$jsonOnly"
            # An accepted stdout difference is explained by the report field, so
            # dumping two whole documents would only bury the real defect.
            if (-not $sameOut -and -not $sarifOnly -and -not $jsonOnly) {
                $detail += "`n  baseline stdout:`n$([Text.Encoding]::UTF8.GetString($before.Stdout))"
                $detail += "`n  head stdout:`n$([Text.Encoding]::UTF8.GetString($after.Stdout))"
            }
            if (-not $sameErr) {
                $detail += "`n  baseline stderr:`n$([Text.Encoding]::UTF8.GetString($before.Stderr))"
                $detail += "`n  head stderr:`n$([Text.Encoding]::UTF8.GetString($after.Stderr))"
            }
            $failures.Add($detail)
        }
        return $after
    }

    foreach ($fixture in $fixtures) {
        foreach ($format in $formats) {
            foreach ($selection in $selections) {
                $arguments = @($fixture.Name, "--output-format=$format") + $selection.Extra
                Compare-Case -Name "$($fixture.Name)/$format/$($selection.Name)" -Format $format -Arguments $arguments | Out-Null
            }
        }
    }
    $corpus = @{}
    foreach ($format in $formats) {
        foreach ($selection in $selections) {
            $arguments = @('.', "--output-format=$format") + $selection.Extra
            $corpus["$format/$($selection.Name)"] = Compare-Case -Name "corpus-$format/$($selection.Name)" -Format $format -Arguments $arguments
        }
    }
    foreach ($name in $stdinFixtures) {
        $text = [IO.File]::ReadAllText((Join-Path $FixtureDir $name))
        foreach ($format in $formats) {
            Compare-Case -Name "stdin-$name/$format" -Format $format -Arguments @('-', '--stdin-filepath=virtual.verse', "--output-format=$format") -InputText $text | Out-Null
        }
    }

    # Anti-vacuity: equality only proves something when the compared output is
    # non-trivial. A corpus run that reported no diagnostic, or a format that
    # serialized nothing, would make every comparison trivially true.
    foreach ($case in $corpus.Keys) {
        $result = $corpus[$case]
        $format = $case.Split('/')[0]
        $stdout = [Text.Encoding]::UTF8.GetString($result.Stdout)
        if ([string]::IsNullOrWhiteSpace($stdout)) { throw "Corpus run '$case' produced no output; parity would be vacuous" }
        $ruleHits = ([regex]::Matches($stdout, 'V1001|V1002|V1003|V2001|V2002')).Count
        if ($ruleHits -lt 1) { throw "Corpus run '$case' reported no rule ID; the sweep never exercised a diagnostic" }
        if ($case -like 'sarif/*') {
            if ($stdout -notmatch '"version"\s*:\s*"2\.1\.0"' -or $stdout -notmatch '"results"\s*:\s*\[') {
                throw "SARIF corpus run '$case' is not a SARIF 2.1.0 document with results; parity would not cover SARIF"
            }
        }
        if ($case -like 'json/*') {
            if ($stdout -notmatch '"diagnostics"\s*:\s*\[' -or $stdout -notmatch '"summary"') {
                throw "JSON corpus run '$case' is missing the diagnostics/summary envelope; parity would not cover JSON"
            }
        }
    }
    $formatsSeen = @($corpus.Keys | ForEach-Object { $_.Split('/')[0] } | Sort-Object -Unique)
    if ($formatsSeen.Count -ne 3) { throw "Expected text, JSON and SARIF runs; observed: $($formatsSeen -join ', ')" }

    New-Item -ItemType Directory -Force -Path $ReportDir | Out-Null
    [pscustomobject]@{
        baseBranch      = $BaseBranch
        baseRefSpec     = $BaseRef
        baseCommit       = $baseSha
        headCommit       = $headSha
        profile          = $Profile
        fixtures         = @($fixtures.Name)
        comparisons      = $comparisons.Count
        formatsExercised = $formatsSeen
        sarifDriverRuleAdditionCount = @($comparisons | Where-Object { $_.sarifDriverRuleAdded }).Count
        sarifFixableFlagChangeCount = @($comparisons | Where-Object { $_.sarifFixableFlagChanges -gt 0 }).Count
        jsonSuppressedByAdditionCount = @($comparisons | Where-Object { $_.jsonSuppressedByAddition }).Count
        suppressedByFieldCount = @($comparisons | Where-Object { $_.suppressedByFields -gt 0 } | ForEach-Object { $_.suppressedByFields } | Measure-Object -Sum).Sum
        mismatchCount    = $failures.Count
        results          = $comparisons
    } | ConvertTo-Json -Depth 6 | Set-Content -Path (Join-Path $ReportDir 'report.json') -Encoding utf8

    if ($failures.Count -gt 0) {
        foreach ($failure in $failures) { Write-Output $failure }
        throw "Pattern parity failed: $($failures.Count) of $($comparisons.Count) comparisons differ between $baseSha and $headSha"
    }
    # State exactly what was proven: byte equality everywhere except the cases
    # whose only difference was one of the two documented exceptions.
    $added = @($comparisons | Where-Object { $_.sarifDriverRuleAdded }).Count
    $flags = @($comparisons | Where-Object { $_.sarifFixableFlagChanges -gt 0 }).Count
    $json = @($comparisons | Where-Object { $_.jsonSuppressedByAddition }).Count
    $fields = @($comparisons | Where-Object { $_.suppressedByFields -gt 0 } | ForEach-Object { $_.suppressedByFields } | Measure-Object -Sum).Sum
    $byteExact = $comparisons.Count - $added - $json
    $summary = "Pattern parity: BYTE-IDENTICAL across $byteExact comparisons ($($fixtures.Count) fixtures x text/JSON/SARIF + corpus and stdin runs) between $baseSha and $headSha."
    if ($added -gt 0) {
        $summary += " A further $added SARIF comparison(s) differ only by registry-derived driver rule entries — an added rule or a rule flipped to fixable — with every other SARIF field and every other driver rule field unchanged; see sarifDriverRuleAdded and sarifFixableFlagChanges in the report."
    }
    if ($json -gt 0) {
        $summary += " A further $json JSON comparison(s) differ only by the additive suppressedBy field on $fields diagnostic(s) — well formed for each diagnostic's own suppressed boolean — with every other field of the document unchanged; see jsonSuppressedByAddition and suppressedByFields in the report."
    }
    Write-Output $summary
} finally {
    Pop-Location
    $env:Path = $savedPath
    # Restore every variable this script touched, including "originally unset":
    # assigning $null to an $env: variable removes it.
    $env:RUSTUP_TOOLCHAIN = $savedToolchain
    $env:CARGO_TARGET_DIR = $savedTargetDir
    $env:RUSTC = $savedRustc
    $env:RUSTDOC = $savedRustdoc
    if ($worktree -and (Test-Path $worktree)) {
        & git -C $repo worktree remove --force $worktree
        if ($LASTEXITCODE -ne 0) { Remove-Item -Recurse -Force $worktree -ErrorAction SilentlyContinue }
    }
}
