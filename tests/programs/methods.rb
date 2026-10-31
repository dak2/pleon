def square(x)
  x * x
end

def even(n)
  n % 2 == 0
end

def collatz_steps(n)
  steps = 0
  while n != 1
    n = even(n) ? n / 2 : 3 * n + 1
    steps += 1
  end
  steps
end

def show(a, flag)
  puts a
  puts flag
end

def nothing
end

show(square(12), even(7))
puts collatz_steps(27)
nothing
