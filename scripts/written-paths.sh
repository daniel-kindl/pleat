#!/usr/bin/env bash
# Prints each path that a traced program changed or opened to change, one on a
# line. What is not known to only read counts as a change, so a new system call
# cannot go by unseen.
#
# Usage: scripts/written-paths.sh <trace>, a file of
#   strace -f -qq -y -s 4096 -e trace=%file,bind,fchmod,fchown,fsetxattr,fremovexattr
set -euo pipefail
trace=${1:?usage: written-paths.sh <trace>}
awk '
  BEGIN {
    split("access faccessat faccessat2 stat lstat newfstatat statx statfs readlink readlinkat " \
      "execve execveat chdir getcwd getxattr lgetxattr listxattr llistxattr inotify_add_watch", names, " ")
    for (i in names) reads[names[i]] = 1
  }
  # A call prints its paths, a relative one after the folder that it is in. A
  # call with a file descriptor alone prints the path of that.
  function paths(call,   name, folder, printed, token) {
    if (call !~ /^[a-z0-9_]+\(/ || call ~ /\) += -1 E[A-Z0-9]+ \([^"]*\)$/) return
    name = substr(call, 1, index(call, "(") - 1)
    if (name in reads) return
    if (name ~ /^open(at2?)?$/) {
      if (call !~ /O_(WRONLY|RDWR|CREAT|TRUNC|TMPFILE)/) return
      # Where a link in the path has led.
      if (match(call, /\) += [0-9]+<\/[^>]*>/)) {
        token = substr(call, RSTART, RLENGTH - 1)
        sub(/^[^<]*</, "", token)
        print token
      }
    }
    # A socket has a file only with this.
    if (name == "bind" && call !~ /sun_path="/) return
    sub(/\) += [^"]*$/, "", call)
    # The rest of these are no paths: names and values of attributes.
    if (name ~ /xattr$/ || name ~ /^fch(mod|own)$/) sub(/, .*/, "", call)
    while (match(call, /<[^>]*>|"[^"]*"/)) {
      token = substr(call, RSTART + 1, RLENGTH - 2)
      if (substr(call, RSTART, 1) == "<") {
        folder = token
      } else {
        if (token == "") token = folder
        else if (token !~ /^\// && folder != "") token = folder "/" token
        print token
        printed = 1
      }
      call = substr(call, RSTART + RLENGTH)
    }
    if (!printed) print (folder != "" ? folder : name " without a path")
  }
  {
    thread = $1
    sub(/^[0-9]+ +/, "")
    if (sub(/ *<unfinished \.\.\.>$/, "")) {
      held[thread] = $0
      next
    }
    if (sub(/^<\.\.\. [a-z0-9_]+ resumed>/, "")) {
      $0 = held[thread] $0
      delete held[thread]
    }
    paths($0)
  }
  END { for (thread in held) paths(held[thread]) }
' "$trace"
