def guarded
  yield 1
  yield 2
rescue => e
  puts e.message
end

def ret_find
  guarded do |i|
    return i * 7 if i == 2
  ensure
    puts i
  end
  0
end

puts ret_find
