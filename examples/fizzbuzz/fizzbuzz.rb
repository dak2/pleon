def fizzbuzz(n)
  if n % 15 == 0
    "FizzBuzz"
  elsif n % 3 == 0
    "Fizz"
  elsif n % 5 == 0
    "Buzz"
  else
    n.to_s
  end
end

def fib(n)
  return n if n < 2
  fib(n - 1) + fib(n - 2)
end

i = 1
while i <= 15
  puts fizzbuzz(i)
  i += 1
end
puts "fib(30) = #{fib(30)}"
