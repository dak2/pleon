def rs_ratio(a, b)
  a / b
rescue ZeroDivisionError => e
  puts "rescued: #{e.message}"
  0
end

puts rs_ratio(10, 2)
puts rs_ratio(1, 0)

xs = [1, 2, 3]
begin
  puts xs.fetch(5)
rescue IndexError => e
  puts e.message
end

h = { "a" => 1 }
begin
  puts h.fetch("b")
rescue KeyError => e
  puts e.message
end

begin
  puts 7 % 0
rescue IndexError
  puts "wrong clause"
rescue ZeroDivisionError, KeyError
  puts "second clause"
else
  puts "no else"
end

begin
  puts xs.fetch(1)
rescue IndexError
  puts "not reached"
else
  puts "else ran"
end

begin
  puts h.fetch("z")
rescue StandardError => err
  puts "standard: #{err.message}"
end

total = 0
[2, 0, 5].each do |d|
  begin
    total += 10 / d
  rescue ZeroDivisionError
    total += 100
  end
end
puts total
