def rx_swallow
  begin
    raise "lost"
  ensure
    return 5
  end
end

def rx_chain
  begin
    raise "one"
  ensure
    raise "two"
  end
end

begin
  rx_chain
rescue => e
  puts "outer #{e.message}"
end

begin
  begin
    raise "one"
  ensure
    raise "two"
  end
rescue => e
  puts "inline #{e.message}"
end

puts rx_swallow

[1, 2].each do |i|
  begin
    raise "lost"
  ensure
    puts "e#{i}"
    next
  end
end

r = [1, 2, 3].each do |i|
  begin
    raise "lost"
  ensure
    break
  end
end
puts "ok"
