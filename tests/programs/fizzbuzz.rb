# Integer-only FizzBuzz: -3, -5 and -15 stand for Fizz, Buzz and FizzBuzz.
i = 1
while i <= 30
  if i % 15 == 0
    puts(-15)
  elsif i % 3 == 0
    puts(-3)
  elsif i % 5 == 0
    puts(-5)
  else
    puts i
  end
  i += 1
end
