def rs_guarded(n)
  begin
    return n * 2 if n > 5
    puts "body #{n}"
  ensure
    puts "ensure #{n}"
  end
  n
end

puts rs_guarded(1)
puts rs_guarded(9)

begin
  begin
    puts 1 / 0
  ensure
    puts "inner ensure"
  end
rescue ZeroDivisionError => e
  puts "outer: #{e.message}"
end

[1, 2, 3, 4].each do |i|
  begin
    next if i == 2
    break if i == 4
    puts "item #{i}"
  ensure
    puts "done #{i}"
  end
end

i = 0
while i < 3
  begin
    i += 1
    next if i == 1
    puts "loop #{i}"
  ensure
    puts "after #{i}"
  end
end

r = begin
  10
rescue StandardError
  20
else
  30
ensure
  puts "value ensure"
end
puts r
