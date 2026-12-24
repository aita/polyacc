package main

import (
	"fmt"
	"math"
	"os"
	"strconv"
	"strings"
	"syscall"

	"growthtest/growth"
)

func clock() float64 {
	var u syscall.Rusage
	if err := syscall.Getrusage(syscall.RUSAGE_SELF, &u); err != nil {
		panic(err)
	}
	return float64(u.Utime.Sec+u.Stime.Sec) + float64(u.Utime.Usec+u.Stime.Usec)/1e6
}

func text(f []string, n int) string {
	var b strings.Builder
	for k := 0; k < 5; k++ {
		times := 1
		if k%2 == 1 {
			times = n
		}
		for i := 0; i < times; i++ {
			b.WriteString(strings.ReplaceAll(strings.ReplaceAll(f[4+k], "@", strconv.Itoa(i)), "~", "\n"))
		}
	}
	return b.String()
}

func cost(f []string, n int) float64 {
	s := text(f, n)
	all := &growth.ParseOptions{MaxErrors: math.MaxInt, MaxDepth: math.MaxInt}
	t := clock()
	switch f[1] {
	case "items":
		v, err := growth.ParseItems(s, all)
		if f[2] == "1" {
			failed, _ := err.(*growth.ParseError)
			if failed != nil {
				for _, e := range failed.Errors {
					_ = e.Error()
				}
			}
			if failed == nil || failed.HasValue {
				growth.ToSexp(v)
			}
		}
	case "names":
		growth.ParseNames(s, all)
	case "ints":
		growth.ParseInts(s, all)
	case "turned":
		growth.ParseTurned(s, all)
	default:
		growth.ParseLetters(s, all)
	}
	return clock() - t
}

func main() {
	data, err := os.ReadFile(os.Args[len(os.Args)-1])
	if err != nil {
		panic(err)
	}
	for _, line := range strings.Split(strings.TrimRight(string(data), "\n"), "\n") {
		f := strings.Split(line, "\t")
		limit, _ := strconv.Atoi(f[3])
		n, _ := strconv.Atoi(f[9])
		one := cost(f, n)
		for one < 0.005 && n < limit {
			n *= 2
			one = cost(f, n)
		}
		fmt.Printf("%s\t%d\t%f\t%f\n", f[0], n, one, cost(f, 8*n))
	}
}
