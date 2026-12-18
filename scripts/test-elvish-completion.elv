# Run from the repo root in a terminal: elvish -db '' -rc scripts/test-elvish-completion.elv
# The edit module is only available in interactive shells.
fn complete {|previous|
  $edit:completion:arg-completer[vx] vx $previous --tu
}

var result = ?(
  eval (slurp < contrib/completion/vx.elv)
  fn check-override {|previous override|
    var flags = [(complete $previous | each {|candidate|
      if (eq (kind-of $candidate) string) { put $candidate } else { put $candidate[stem] }
    })]
    if (not (has-value $flags $override)) {
      fail "Missing "$override" after vx "$previous
    }
  }
  check-override --tutor --tutor-ko
  check-override --tutor-ko --tutor
  for stop [--help --version -V --health] {
    if (!= (count [(complete $stop)]) 0) {
      fail "Unexpected completions after vx "$stop
    }
  }
)
if (not $result) {
  echo $result
  exit 1
}
exit 0
