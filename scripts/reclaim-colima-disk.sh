#!/usr/bin/env bash
# Says whether Colima's data disk file holds space Docker no longer uses, and returns it with
# fstrim only when told to. The disk file of a Colima VM does not shrink when the VM frees space:
# on one machine it held 50.7 GB on the host for about 10 GB of images, and `fstrim` returned
# 39.4 GiB with nothing deleted.
#
#   reclaim-colima-disk.sh            print the sizes and whether fstrim is worth running (read-only)
#   reclaim-colima-disk.sh --print    the same, and say the command --apply would run; runs nothing
#   reclaim-colima-disk.sh --apply    the same, then run `colima ssh -- sudo fstrim -av`
#
# The file is looked for at the usual places under ~/.colima; --disk-file FILE (or COLIMA_DISK_FILE)
# names it. Its size on the host is the blocks `ls -s` reports times 512, which is what the file
# takes, not its apparent size. It does not stop Docker, delete an image or run a prune.
set -euo pipefail
# A decimal point, whatever the locale.
export LC_ALL=C

# What the file may hold above Docker's own total before a trim is worth the wait.
worth=5000000000

mode=report
disk_file=${COLIMA_DISK_FILE:-}
while (($#)); do
  case $1 in
    --print) mode=print ;;
    --apply) mode=apply ;;
    --disk-file)
      shift
      disk_file=${1:?--disk-file needs a file}
      ;;
    -h | --help)
      sed -n '2,12p' "$0"
      exit 0
      ;;
    *)
      echo "reclaim-colima-disk: unknown argument $1" >&2
      exit 2
      ;;
  esac
  shift
done

if [[ -z $disk_file ]]; then
  for candidate in "$HOME/.colima/_lima/_disks/colima/datadisk" "$HOME/.colima/_lima/colima/diffdisk"; do
    if [[ -e $candidate ]]; then
      disk_file=$candidate
      break
    fi
  done
fi
if [[ -z $disk_file || ! -e $disk_file ]]; then
  echo "reclaim-colima-disk: no Colima disk file found: give --disk-file FILE" >&2
  exit 1
fi

gb() { awk -v b="$1" 'BEGIN { printf "%.1f GB", b / 1000000000 }'; }

# Blocks of 512 bytes, as `ls -s` says them when BLOCKSIZE is 512.
# shellcheck disable=SC2012 # ls -s is the block count of what the file takes; find has no such field
blocks=$(BLOCKSIZE=512 ls -s "$disk_file" | awk 'NR == 1 { print $1 }')
on_host=$((blocks * 512))

# Docker's totals: the Size column of each row, in the units it prints (B, kB, MB, GB, TB).
docker_total=$(docker system df --format '{{.Type}}	{{.Size}}' | awk -F '\t' '
  {
    n = $2 + 0
    u = $2
    sub(/^[0-9.]+/, "", u)
    m = 1
    if (u == "kB" || u == "KB") m = 1000
    else if (u == "MB") m = 1000000
    else if (u == "GB") m = 1000000000
    else if (u == "TB") m = 1000000000000
    total += n * m
  }
  END { printf "%.0f", total }')

echo "Colima disk file: $disk_file"
echo "  size on the host: $(gb "$on_host") ($on_host bytes, $blocks blocks of 512)"
echo "  docker system df: $(gb "$docker_total") ($docker_total bytes: images, containers, volumes and build cache)"
gap=$((on_host - docker_total))
if ((gap >= worth)); then
  echo "The file holds $(gb "$gap") more than Docker uses: fstrim is worth running."
else
  echo "The file holds $(gb "$gap") more than Docker uses, under $(gb "$worth"): fstrim is not worth running."
fi

case $mode in
  print)
    echo "With --apply it would run: colima ssh -- sudo fstrim -av"
    ;;
  apply)
    echo "Running: colima ssh -- sudo fstrim -av"
    colima ssh -- sudo fstrim -av
    ;;
  report)
    echo "Nothing was changed. --apply runs the trim; --print says what it would run."
    ;;
esac
