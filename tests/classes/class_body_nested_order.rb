class CbnOuter
  puts 1

  class Inner
    puts 2

    module Deep
      puts 3
    end
  end

  puts 4
end

module CbnMod
  puts 5
  class In
    puts 6
  end
  puts 7
end
