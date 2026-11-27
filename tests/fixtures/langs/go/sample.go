package demo

import "fmt"

type Greeter struct{}

func helper() int {
	return 1
}

func run() int {
	fmt.Println("x")
	return helper()
}
