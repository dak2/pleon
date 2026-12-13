class RsError < StandardError
end

class RsDbError < RsError
end

b = RsError.new("base")
c = RsDbError.new("child")
puts b.class
puts c.class.name
puts "#{c.class} < #{b.class}"
puts c.class == RsDbError
puts c.class == RsError
puts c.class != RsError
puts b.class.to_s
puts b.class.inspect

begin
  raise c
rescue RsError => e
  puts "#{e.class}: #{e.message}"
  puts e.class == RsDbError
end

begin
  [1].fetch(5)
rescue => e
  puts e.class
end

k = RsDbError
puts k
puts k == c.class

class RxFirst < StandardError
end

n = 3
m = n > 2 ? RsDbError : (n > 5 ? RsError : RsDbError)
puts m
m = RsDbError
puts m
pick = n > 2 ? RsDbError.new("a") : RxFirst.new("b")
puts pick.class
puts (n > 5 ? RsDbError.new("a") : RxFirst.new("b")).class
