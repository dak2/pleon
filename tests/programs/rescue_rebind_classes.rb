class RxFirst < StandardError
end

class RxSecond < StandardError
end

begin
  raise RxFirst, "first"
rescue RxFirst => e
  puts e.message
end

begin
  raise ArgumentError, "second"
rescue ArgumentError => e
  puts e.message
end

begin
  1 / 0
rescue ZeroDivisionError => e
  puts e.message
end

begin
  raise RxSecond, "third"
rescue RxSecond, RxFirst => e
  puts e.message
end
