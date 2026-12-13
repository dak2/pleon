begin
  x = 1
  raise "a"
rescue
  puts x
end

def rx_partial(n)
  begin
    first = n * 2
    raise "stop" if n > 1
    second = first + 1
  rescue => e
    puts e.message
    puts first.nil?
    puts second.nil?
    puts second
    puts first
  ensure
    puts second.nil?
  end
  n
end

rx_partial(1)
rx_partial(2)

begin
  raise "early"
  y = 5
rescue
  puts y.nil?
end

begin
  z = 3
rescue
  puts "unreached"
else
  puts z
ensure
  puts z
end
